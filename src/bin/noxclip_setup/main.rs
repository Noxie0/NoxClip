//! NoxClip Setup: one small window that installs, updates, repairs or removes
//! NoxClip. The work is done in `install`. It looks for a newer version first
//! and installs that instead of the one it has in it.
//!
//! `--uninstall` goes straight to removing. With `--quiet` either happens
//! without a window, and `--force` then ends a NoxClip that is in the way.
//! `--dir <folder>` names the folder, and `--portable` keeps
//! the settings in there and makes no shortcuts.
//!
//! Made after the installer of the original.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Align, Context, CursorIcon, Id, Layout, Margin, Pos2, Rect, RichText, Rounding, Sense, Ui, Vec2,
    ViewportCommand,
};
use rewarp::nvidia_opengl;
use rewarp::scripted::{self, Script};
use rewarp::ui_kit::theme::{color, radius, space, text};
use rewarp::ui_kit::{close_button_at, icons, Button, Toggle};
use rewarp::updater::ReleaseInfo;
use rewarp::win_ffi::{apply_win11_rounded_corners_to_active_window, pick_install_folder_dialog};

mod checks;
mod install;

use install::{Target, Task};

const SIZE: Vec2 = Vec2::new(520.0, 632.0);
/// The strip at the top that moves the window.
const BAR_H: f32 = 44.0;
/// NoxClip usually closes within this time.
const CLOSES_WITHIN: Duration = Duration::from_secs(3);
const LOST: &str = "Unsaved edits and the current replay are lost";
/// After uninstalling, Setup closes itself after this long.
const STAY_SECS: f64 = 20.0;

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Install,
    Remove,
}

enum Phase {
    Ready,
    Working { progress: Arc<AtomicU32>, result: Receiver<Result<Option<&'static str>, String>>, closing: Closing },
    /// With a line about what is left, if anything is.
    Done { at: f64, note: Option<&'static str> },
    Failed(String),
}

/// How long NoxClip has been asked to close.
#[derive(Default)]
struct Closing {
    since: Option<Instant>,
    forced: bool,
}

/// Whether there is a newer version than the one in this Setup.
enum Newest {
    Looking(Receiver<Option<ReleaseInfo>>),
    /// `None`: this one is the newest, or nobody could be asked.
    Known(Option<ReleaseInfo>),
}

struct Setup {
    job: Job,
    /// It was opened to remove NoxClip, so there is no way back.
    only_removes: bool,
    /// What the running job does, to name it.
    task: Task,
    newest: Newest,
    /// When removing: settings and backups stay.
    keep: bool,
    /// Opens NoxClip when Setup is closed after installing.
    run: bool,
    /// What to open once the window is gone.
    opens: Arc<Mutex<Option<Target>>>,
    /// Where the clips are, to say that they stay.
    clips: Option<String>,
    target: Target,
    phase: Phase,
    logo: egui::TextureHandle,
    rounded: bool,
    script: Script,
    /// What the check of this PC found; it runs while the window is up.
    pc: checks::PcCheck,
    /// NoxClip will change a setting of the NVIDIA driver at its first start.
    changes_nvidia: bool,
}

impl Setup {
    fn new(ctx: &Context, job: Job, opens: Arc<Mutex<Option<Target>>>) -> Self {
        ctx.set_fonts(rewarp::ui_kit::fonts::definitions());
        ctx.style_mut(|s| {
            s.visuals = egui::Visuals::dark();
            s.interaction.selectable_labels = false;
        });
        let logo = rewarp::app_icon::render_icon_rgba(192);
        let logo = egui::ColorImage::from_rgba_unmultiplied([192, 192], &logo);
        let clips = install::clips_folder().map(|p| p.to_string_lossy().into_owned());
        let (newest, pc) = match job {
            Job::Install => (look_for_newest(ctx), checks::PcCheck::start(ctx, clips.clone())),
            Job::Remove => (Newest::Known(None), checks::PcCheck::default()),
        };
        Self {
            job,
            only_removes: job == Job::Remove,
            task: Task::Install,
            newest,
            keep: true,
            run: true,
            opens,
            clips,
            target: with_options(install::find_target()),
            phase: Phase::Ready,
            logo: ctx.load_texture("logo", logo, egui::TextureOptions::LINEAR),
            rounded: false,
            script: Script::default(),
            pc,
            changes_nvidia: job == Job::Install && install::changes_nvidia(),
        }
    }

    fn newer(&self) -> Option<&ReleaseInfo> {
        match &self.newest {
            Newest::Known(newer) => newer.as_ref(),
            Newest::Looking(_) => None,
        }
    }

    /// The version that will be there afterwards.
    fn version(&self) -> String {
        self.newer().map_or_else(rewarp::fork::version, |release| release.version.clone())
    }

    fn start(&mut self, ctx: &Context, force: bool) {
        self.task = Task::of(&self.target, &self.version());
        let progress = Arc::new(AtomicU32::new(0));
        let (tx, result) = mpsc::channel();
        std::thread::spawn({
            let (target, newer, progress, ctx) = (self.target.clone(), self.newer().cloned(), progress.clone(), ctx.clone());
            let (job, keep) = (self.job, self.keep);
            move || {
                let _ = tx.send(match job {
                    Job::Install => install::install(&target, newer.as_ref(), &progress, false, force).map(|()| None),
                    Job::Remove => install::uninstall(keep, &progress, force),
                });
                ctx.request_repaint();
            }
        });
        self.phase = Phase::Working { progress, result, closing: Closing { since: None, forced: force } };
    }

    fn ready(&mut self, ui: &mut Ui) {
        let version = self.version();
        let task = Task::of(&self.target, &version);
        let there = self.target.version();
        let (heading, line) = match (task, &there) {
            (Task::Install, _) => ("Install NoxClip", format!("Version {version}")),
            (Task::Update, Some(there)) => ("Update NoxClip", format!("From {there} to {version}")),
            (Task::Update, None) => ("Update NoxClip", format!("To version {version}")),
            (Task::Repair, _) => ("NoxClip is installed", format!("Version {}", there.as_deref().unwrap_or(&version))),
        };
        title(ui, heading, &line);
        self.folder_row(ui, task);
        if task == Task::Install && !self.target.portable {
            ui.add_space(space::SM);
            toggle_row(ui, "Desktop shortcut", &mut self.target.desktop);
            ui.add_space(space::SM);
            toggle_row(ui, "Start menu shortcut", &mut self.target.start_menu);
            ui.add_space(space::SM);
            toggle_row(ui, "Start with Windows", &mut self.target.start_with_windows);
        }
        if self.changes_nvidia && !self.target.portable {
            ui.add_space(space::SM);
            row(ui, |ui| {
                ui.label(RichText::new("EXPERIMENTAL").font(text::title()).color(color::WARNING));
                ui.add_space(space::SM);
                two_lines(ui, "Changes an NVIDIA setting", "For OpenGL games like Minecraft.").on_hover_text(
                    "NoxClip sets \"Vulkan/OpenGL present method\" to \"Prefer layered on DXGI Swapchain\" for all games when it first opens. OpenGL and Vulkan games can have slightly more input lag or a little less FPS, and a few programs may flicker. You can change it back there or in its settings.",
                );
            });
        }
        if task == Task::Repair {
            ui.add_space(space::SM);
            row(ui, |ui| {
                two_lines(ui, "Repair", "Replaces the program files. Your settings and clips stay.");
            });
        }
        ui.add_space(space::MD);
        self.pc.show(ui);

        // Until it is known which version it will be.
        let looking = matches!(self.newest, Newest::Looking(_));
        let label = match task {
            Task::Install if self.pc.blocks() => "Install anyway",
            Task::Install => "Install",
            Task::Update => "Update",
            Task::Repair => "Repair",
        };
        let label = if looking { "Looking for the newest version" } else { label };
        let main = if self.pc.blocks() { Button::secondary(label) } else { Button::accent(label) };
        let (go, remove) = bottom(ui, |ui| {
            let remove = task != Task::Install && ui.add(Button::secondary("Uninstall").full_width()).clicked();
            if task != Task::Install {
                ui.add_space(space::SM);
            }
            (ui.add(main.full_width().enabled(!looking)).clicked(), remove)
        });
        if go {
            self.start(&ui.ctx().clone(), false);
        } else if remove {
            self.job = Job::Remove;
        }
    }

    fn folder_row(&mut self, ui: &mut Ui, task: Task) {
        row(ui, |ui| {
            ui.label(icons::text(icons::FOLDER, 18.0, color::TEXT_MUTED));
            ui.add_space(space::XS);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // One that is there stays where it is.
                if task == Task::Install && ui.add(Button::secondary("Change").small()).clicked() {
                    if let Some(dir) = pick_install_folder_dialog(&self.target.dir) {
                        // Always a folder of its own.
                        let dir = Path::new(&dir);
                        let own = dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("NoxClip"));
                        let dir = if own || Target::at(dir).exists() { dir.to_owned() } else { dir.join("NoxClip") };
                        let found = Target::at(&dir);
                        let portable = if found.exists() { found.portable } else { self.target.portable };
                        let Target { desktop, start_menu, start_with_windows, .. } = self.target;
                        self.target = Target { portable, desktop, start_menu, start_with_windows, ..found };
                    }
                }
                ui.add_space(space::SM);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    two_lines(ui, "Folder", &self.target.dir).on_hover_text(&self.target.dir);
                });
            });
        });
    }

    fn ready_to_remove(&mut self, ui: &mut Ui) {
        title(ui, "Uninstall NoxClip?", "Your clips stay on this PC");
        if let Some(clips) = &self.clips {
            row(ui, |ui| {
                ui.label(icons::text(icons::FOLDER, 18.0, color::TEXT_MUTED));
                ui.add_space(space::XS);
                two_lines(ui, "Your clips", clips).on_hover_text(clips);
            });
            ui.add_space(space::SM);
        }
        let what = "Everything is back if you install NoxClip again.";
        switch_row(ui, "Keep settings and backups", what, &mut self.keep);
        let only = self.only_removes;
        let (go, back) = bottom(ui, |ui| {
            let back = !only && ui.add(Button::secondary("Back").full_width()).clicked();
            if !only {
                ui.add_space(space::SM);
            }
            (ui.add(Button::danger("Uninstall").full_width()).clicked(), back)
        });
        if go {
            self.start(&ui.ctx().clone(), false);
        } else if back {
            self.job = Job::Install;
        }
    }

    /// True when the user does not want to wait for NoxClip to close.
    fn working(&self, ui: &mut Ui, progress: &AtomicU32, waits: bool) -> bool {
        let heading = match (self.job, self.task) {
            (Job::Remove, _) => "Uninstalling NoxClip",
            (_, Task::Install) => "Installing NoxClip",
            (_, Task::Update) => "Updating NoxClip",
            (_, Task::Repair) => "Repairing NoxClip",
        };
        let downloads = self.job == Job::Install && self.newer().is_some();
        let line = match progress.load(Ordering::Acquire) {
            _ if waits => "Waiting for NoxClip to close",
            before if downloads && before < install::CLOSING => "Downloading the newest version",
            _ => "This takes a few seconds",
        };
        title(ui, heading, line);
        ui.add_space(space::XXL);
        let done = progress.load(Ordering::Acquire) as f32 / 100.0;
        let done = ui.ctx().animate_value_with_time(Id::new("progress"), done, 0.3);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
        let round = Rounding::same(3.0);
        ui.painter().rect_filled(bar, round, color::RAISED);
        let filled = Vec2::new((bar.width() * done).max(6.0), 6.0);
        ui.painter().rect_filled(Rect::from_min_size(bar.min, filled), round, color::ACCENT_DEFAULT);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        waits && bottom(ui, force_button)
    }

    /// What is opened after the window: nothing before all is in place.
    fn to_open(&self) -> Option<Target> {
        let installed = self.job == Job::Install && matches!(self.phase, Phase::Done { .. });
        (installed && self.run).then(|| self.target.clone())
    }

    fn done(&mut self, ui: &mut Ui, note: Option<&str>) -> bool {
        if self.job == Job::Remove {
            title(ui, "NoxClip is uninstalled", note.unwrap_or("Your clips are still there"));
            return bottom(ui, |ui| ui.add(Button::secondary("Close").full_width()).clicked());
        }
        let heading = match self.task {
            Task::Install => "NoxClip is installed",
            Task::Update => "NoxClip is up to date",
            Task::Repair => "NoxClip is repaired",
        };
        title(ui, heading, &format!("Version {}", self.version()));
        toggle_row(ui, "Run NoxClip", &mut self.run);
        bottom(ui, |ui| ui.add(Button::accent("Close").full_width()).clicked())
    }
}

/// The button, and above it what it costs.
fn force_button(ui: &mut Ui) -> bool {
    let clicked = ui.add(Button::danger("Force quit NoxClip").full_width()).clicked();
    ui.add_space(space::SM);
    ui.label(RichText::new(LOST).font(text::caption()).color(color::TEXT_MUTED));
    clicked
}

fn look_for_newest(ctx: &Context) -> Newest {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(newest());
        ctx.request_repaint();
    });
    Newest::Looking(rx)
}

/// A release that is newer than this Setup and can be installed from here.
/// Without the internet it is the version in here.
fn newest() -> Option<ReleaseInfo> {
    if scripted::var("REWARP_DEV_OFFLINE").is_some() {
        return None;
    }
    let found = rewarp::updater::check_latest_release().unwrap_or_else(|why| {
        rewarp::log::warn("installer", &why);
        None
    });
    found.filter(|release| release.installer.is_some())
}

/// The logo with a heading and a line under it.
fn title(ui: &mut Ui, heading: &str, line: &str) {
    ui.spacing_mut().item_spacing.y = space::XS;
    ui.label(RichText::new(heading).font(text::heading()).color(color::TEXT_BRIGHT));
    ui.label(RichText::new(line).font(text::body()).color(color::TEXT_MUTED));
    ui.add_space(space::XL);
}

fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(radius::MD), color::SURFACE);
    let inner = rect.shrink2(Vec2::new(space::MD, 0.0));
    add(&mut ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center))));
}

/// What a row is about, with a smaller line under it.
fn two_lines(ui: &mut Ui, name: &str, what: &str) -> egui::Response {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space(9.0);
        ui.label(RichText::new(name).font(text::label()).color(color::TEXT));
        ui.add(egui::Label::new(RichText::new(what).font(text::caption()).color(color::TEXT_MUTED)).truncate());
    })
    .response
}

/// A switch with only a name.
fn toggle_row(ui: &mut Ui, name: &str, on: &mut bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(radius::MD), color::SURFACE);
    let inner = rect.shrink2(Vec2::new(space::MD, 0.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    child.label(RichText::new(name).font(text::label()).color(color::TEXT));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add(Toggle::new(on, color::ACCENT_DEFAULT));
    });
}

fn switch_row(ui: &mut Ui, name: &str, what: &str, on: &mut bool) {
    row(ui, |ui| {
        two_lines(ui, name, what);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(Toggle::new(on, color::ACCENT_DEFAULT));
        });
    });
}

/// The buttons keep their place whatever is above them.
fn bottom<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::bottom_up(Align::Center), add).inner
}

impl eframe::App for Setup {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if scripted::window_pos().is_some() {
            raw.events.retain(|e| matches!(e, egui::Event::Screenshot { .. }));
            self.script.feed(ctx, raw);
        }
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.rounded = self.rounded || apply_win11_rounded_corners_to_active_window();
        self.draw(ctx);
    }
}

impl Setup {
    fn draw(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if let Newest::Looking(found) = &self.newest {
            if let Ok(found) = found.try_recv() {
                self.newest = Newest::Known(found);
            }
        }
        if let Phase::Working { result, .. } = &self.phase {
            if let Ok(done) = result.try_recv() {
                self.phase = done.map_or_else(Phase::Failed, |note| Phase::Done { at: now, note });
            }
        }
        let mut waits = false;
        if let Phase::Working { progress, closing, .. } = &mut self.phase {
            let now = progress.load(Ordering::Acquire) == install::CLOSING;
            closing.since = closing.since.filter(|_| now).or_else(|| now.then(Instant::now));
            waits = !closing.forced && closing.since.is_some_and(|since| since.elapsed() > CLOSES_WITHIN);
        }
        let (mut close, mut force, mut again) = (false, false, false);
        if let Phase::Done { at, .. } = self.phase {
            // After installing it waits, as closing it opens NoxClip.
            if self.job == Job::Remove {
                close = now - at > STAY_SECS;
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        let frame = egui::Frame::none().fill(color::BG).inner_margin(Margin::same(space::XXL));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            let window = ctx.screen_rect();
            let bar = Rect::from_min_size(window.min, Vec2::new(window.width(), BAR_H));
            if ui.interact(bar, Id::new("move"), Sense::drag()).drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            let busy = matches!(self.phase, Phase::Working { .. });
            if !busy {
                let at = Pos2::new(window.right() - BAR_H / 2.0, BAR_H / 2.0);
                close |= close_button_at(ui, at, 30.0).on_hover_cursor(CursorIcon::PointingHand).clicked();
            }

            ui.vertical_centered(|ui| {
                ui.add_space(space::XL);
                ui.add(egui::Image::new((self.logo.id(), Vec2::splat(72.0))));
                ui.add_space(space::MD);
                match &self.phase {
                    Phase::Ready if self.job == Job::Remove => self.ready_to_remove(ui),
                    Phase::Ready => self.ready(ui),
                    Phase::Working { progress, .. } => force = self.working(ui, progress, waits),
                    Phase::Done { note, .. } => {
                        let note = *note;
                        close |= self.done(ui, note);
                    }
                    Phase::Failed(why) => {
                        let what = match (self.job, self.task) {
                            (Job::Remove, _) => "NoxClip was not uninstalled",
                            (_, Task::Install) => "NoxClip was not installed",
                            (_, Task::Update) => "NoxClip was not updated",
                            (_, Task::Repair) => "NoxClip was not repaired",
                        };
                        title(ui, "That did not work", what);
                        ui.label(RichText::new(why).font(text::body()).color(color::DANGER));
                        let in_use = rewarp::self_update::is_in_use(why);
                        (again, force) = bottom(ui, |ui| {
                            let again = ui.add(Button::primary("Try again").full_width()).clicked();
                            ui.add_space(space::SM);
                            (again, in_use && force_button(ui))
                        });
                    }
                }
            });
        });
        // However the window is closed, also with Alt+F4.
        if let Ok(mut opens) = self.opens.lock() {
            *opens = self.to_open();
        }
        if force {
            if let Phase::Working { closing, .. } = &mut self.phase {
                // The job waits for the programs to be gone, and then goes on.
                closing.forced = true;
                let dir = self.target.dir.clone();
                std::thread::spawn(move || {
                    if let Err(why) = install::force_quit(Path::new(&dir)) {
                        rewarp::log::warn("installer", &why);
                    }
                });
            } else {
                self.start(ctx, true);
            }
        } else if again {
            self.phase = Phase::Ready;
        }
        if close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// `--portable`: settings in the app folder and no shortcuts, for a USB
/// stick. Few need it, so it is not a switch in the window.
fn with_options(mut target: Target) -> Target {
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--portable")) {
        target.portable = true;
    }
    target
}

fn main() -> eframe::Result<()> {
    rewarp::win_ffi::harden_dll_search_order();
    rewarp::log::install_panic_hook("setup");
    let asked = |names: &[&str]| std::env::args().skip(1).any(|a| names.iter().any(|n| a.eq_ignore_ascii_case(n)));
    if asked(&[install::FORCE_QUIT]) {
        install::force_quit_asked();
        return Ok(());
    }
    let force = asked(&["--force"]);
    let job = if asked(&["--uninstall"]) { Job::Remove } else { Job::Install };
    if asked(&["--silent", "--quiet", "/S"]) {
        let progress = AtomicU32::new(0);
        let done = match job {
            Job::Install => install::install(&with_options(install::find_target()), newest().as_ref(), &progress, true, force),
            Job::Remove => install::uninstall(true, &progress, force).map(drop),
        };
        if let Err(why) = done {
            eprintln!("{why}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if install::goes_on_as_admin() {
        return Ok(());
    }
    let icon = egui::IconData { rgba: rewarp::app_icon::render_icon_rgba(256), width: 256, height: 256 };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("NoxClip Setup")
        .with_inner_size(SIZE)
        .with_resizable(false)
        .with_decorations(false)
        .with_icon(icon);
    let at = scripted::window_pos();
    // This window would flicker, too.
    if at.is_none() && job == Job::Install && nvidia_opengl::read() == Some(nvidia_opengl::LAYERED) {
        nvidia_opengl::keep_own_windows_out();
    }
    if let Some(at) = at {
        viewport = viewport.with_position(at).with_active(false).with_taskbar(false);
    }
    let options = eframe::NativeOptions { viewport, centered: at.is_none(), ..Default::default() };
    let opens = Arc::new(Mutex::new(None));
    let shared = opens.clone();
    let result = eframe::run_native("NoxClip Setup", options, Box::new(move |cc| Ok(Box::new(Setup::new(&cc.egui_ctx, job, shared)))));
    let target = opens.lock().ok().and_then(|mut opens| opens.take());
    if let Some(target) = target {
        install::open(&target);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noxclip_is_opened_only_after_installing_and_when_wanted() {
        let mut setup = Setup::new(&Context::default(), Job::Remove, Arc::default());
        assert!(setup.to_open().is_none());
        setup.phase = Phase::Done { at: 0.0, note: None };
        assert!(setup.to_open().is_none(), "it was removed");
        setup.job = Job::Install;
        assert!(setup.to_open().is_some());
        setup.run = false;
        assert!(setup.to_open().is_none());
        (setup.run, setup.phase) = (true, Phase::Failed(String::new()));
        assert!(setup.to_open().is_none(), "nothing is there");
    }

    /// Where every text lies, in a window of our size. It lays out twice, as the
    /// buttons at the bottom take what the frame before left.
    fn texts(setup: &mut Setup, ctx: &Context) -> Vec<(String, Rect)> {
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
        let mut draw = || ctx.run(input(), |ctx| setup.draw(ctx));
        draw();
        let shapes = draw().shapes;
        let text = |s: egui::epaint::ClippedShape| match s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
            _ => None,
        };
        shapes.into_iter().filter_map(text).collect()
    }

    /// The fullest page: all switches of a first install, and the NVIDIA row.
    #[test]
    fn a_first_install_with_an_nvidia_card_fits() {
        let ctx = Context::default();
        let mut setup = Setup::new(&ctx, Job::Remove, Arc::default());
        setup.job = Job::Install;
        setup.target = Target::at(Path::new(r"C:\no such folder\NoxClip"));
        setup.changes_nvidia = true;
        setup.pc = checks::PcCheck::waiting();
        let all = texts(&mut setup, &ctx);
        let find = |what: &str| all.iter().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what}: {all:?}")).1;
        let (experimental, about) = (find("EXPERIMENTAL"), find("Changes an NVIDIA setting"));
        assert!(experimental.right() < about.left() && about.right() < SIZE.x - space::XXL);
        let (check, go) = (find("Checking your PC"), find("Install"));
        assert!(check.bottom() + space::LG < go.top() && go.bottom() < SIZE.y, "{check} {go}");
    }
}
