//! The FPS page: starts a benchmark of a game, lists the ones that were made,
//! and shows one with its numbers and curves.

mod charts;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use egui::{Align, Align2, CursorIcon, Id, Layout, Pos2, Rect, RichText, Rounding, Sense, Ui, Vec2};
use rewarp::config::AppConfig;
use rewarp::ipc::Request;
use rewarp::stats::benchmark::{self, Limit, Listed, Summary};
use rewarp::ui_kit::theme::{chart, color, radius, space, text};
use rewarp::ui_kit::{icons, Button, ConfirmDialog, DialogOutcome};
use rewarp::win_ffi::format_local_datetime;

use self::charts::Series;
use super::widgets;
use crate::state::RewarpUiState;
use crate::ui::tr_ui;

/// What the page remembers.
#[derive(Default)]
pub struct Benchmarks {
    /// Read again every time one was saved.
    list: Option<Arc<OnceLock<Vec<Listed>>>>,
    /// Shown until a newer list is there.
    shown: Vec<Listed>,
    /// How many the recorder had saved at the last look.
    saved: Option<u64>,
    /// The newest is opened when the list is there.
    open_newest: bool,
    open: Option<Open>,
    game: Option<String>,
    /// Waits for a yes.
    deleting: Option<PathBuf>,
}

struct Open {
    listed: Listed,
    curves: Arc<OnceLock<Option<Curves>>>,
}

/// All that is drawn of one, worked out once.
struct Curves {
    card: String,
    size: Option<(u32, u32)>,
    rates: Vec<(f32, f32)>,
    slowest: Vec<(f32, f32)>,
    spread: (u32, Vec<(u32, f32)>),
    cpu: Vec<(f32, f32)>,
    gpu: Vec<(f32, f32)>,
    cpu_temperature: Vec<(f32, f32)>,
    gpu_temperature: Vec<(f32, f32)>,
}

impl Curves {
    fn read(file: &std::path::Path) -> Option<Self> {
        const POINTS: usize = 400;
        let b = benchmark::load(file)?;
        let samples = |value: fn(&benchmark::Sample) -> Option<f32>| {
            let each = b.samples.len() / POINTS + 1;
            b.samples.iter().step_by(each).filter_map(|s| Some((s.at, value(s)?))).collect::<Vec<_>>()
        };
        Some(Self {
            rates: b.rates(POINTS),
            slowest: b.slowest(POINTS),
            spread: b.spread(),
            cpu: samples(|s| s.cpu),
            gpu: samples(|s| s.gpu),
            cpu_temperature: samples(|s| s.cpu_temperature),
            gpu_temperature: samples(|s| s.gpu_temperature),
            card: b.card,
            size: b.size,
        })
    }
}

/// Away from the thread of the window.
fn read<T: Send + Sync + 'static>(ctx: &egui::Context, how: impl FnOnce() -> T + Send + 'static) -> Arc<OnceLock<T>> {
    let slot = Arc::new(OnceLock::new());
    let (out, ctx) = (slot.clone(), ctx.clone());
    std::thread::spawn(move || {
        let _ = out.set(how());
        ctx.request_repaint();
    });
    slot
}

impl Benchmarks {
    /// Keeps the list up to date. `saved`: how many the recorder has saved.
    fn look(&mut self, ctx: &egui::Context, saved: u64) {
        if self.saved.replace(saved).is_some_and(|before| saved > before) {
            (self.list, self.open_newest) = (None, true);
        }
        let list = self.list.get_or_insert_with(|| read(ctx, || benchmark::list(&benchmark::folder(&AppConfig::app_data_dir()))));
        let Some(list) = list.get() else { return };
        if self.shown != *list {
            self.shown.clone_from(list);
        }
        if std::mem::take(&mut self.open_newest) {
            if let Some(newest) = self.shown.first().cloned() {
                self.open(ctx, newest);
            }
        }
    }

    fn open(&mut self, ctx: &egui::Context, listed: Listed) {
        let file = listed.file.clone();
        self.open = Some(Open { listed, curves: read(ctx, move || Curves::read(&file)) });
    }

    fn delete(&mut self, file: PathBuf) {
        self.open = None;
        self.shown.retain(|b| b.file != file);
        self.list = Some(Arc::new(OnceLock::from(self.shown.clone())));
        std::thread::spawn(move || {
            if let Err(e) = std::fs::remove_file(&file) {
                rewarp::log::warn("benchmark", &format!("not deleted: {e}"));
            }
        });
    }
}

pub(super) fn render(ui: &mut Ui, state: &mut RewarpUiState, now: f64) {
    let ctx = ui.ctx().clone();
    let saved = state.snapshot.benchmark.saved;
    state.pages.benchmarks.look(&ctx, saved);
    match state.pages.benchmarks.open.take() {
        Some(open) => {
            if result(ui, state, &open) && state.pages.benchmarks.open.is_none() {
                state.pages.benchmarks.open = Some(open);
            }
        }
        None => overview(ui, state, now),
    }
    if let Some(file) = state.pages.benchmarks.deleting.clone() {
        let dialog = ConfirmDialog::new("delete_benchmark", tr_ui("Delete this benchmark?"), tr_ui("This can't be undone."));
        match dialog.confirm(tr_ui("Delete")).cancel(tr_ui("Cancel")).destructive().show(&ctx) {
            DialogOutcome::Open => {}
            DialogOutcome::Confirmed => {
                state.pages.benchmarks.deleting = None;
                state.pages.benchmarks.delete(file);
            }
            _ => state.pages.benchmarks.deleting = None,
        }
    }
}

// ---------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------

fn overview(ui: &mut Ui, state: &mut RewarpUiState, now: f64) {
    let games = &state.snapshot.capture.games;
    let mut game = state.pages.benchmarks.game.take().filter(|game| games.contains(game));
    if game.is_none() {
        game = state.snapshot.capture.game.clone().filter(|game| games.contains(game)).or_else(|| games.first().cloned());
    }
    let runs = state.snapshot.benchmark.game.is_some();
    let ready = state.settings.helper.is_ready();
    widgets::above_scroll(ui, |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        ui.painter().text(r.left_top(), Align2::LEFT_TOP, tr_ui("FPS"), text::heading(), color::TEXT);
        let line = tr_ui("Measure how smoothly a game really runs.");
        ui.painter().text(Pos2::new(r.left(), r.bottom() + 1.5), Align2::LEFT_BOTTOM, line, text::body(), color::TEXT_MUTED);
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)));
        if runs {
            if right.add(Button::secondary(tr_ui("Stop benchmark")).icon(icons::STOP)).clicked() {
                state.dispatch_ipc(Request::Benchmark(None), now);
            }
        } else if right.add(Button::accent(tr_ui("Start benchmark")).icon(icons::PLAY).enabled(ready && game.is_some())).clicked() {
            state.dispatch_ipc(Request::Benchmark(game.clone()), now);
        }
    });
    ui.add_space(space::XL);
    widgets::page_scroll(ui, "page_fps", |ui| {
        super::settings::benchmark_card(ui, state, &mut game, now);
        let shown = std::mem::take(&mut state.pages.benchmarks.shown);
        if shown.is_empty() && state.pages.benchmarks.list.as_ref().is_some_and(|list| list.get().is_some()) {
            ui.add_space(space::XXL * 2.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr_ui("No benchmarks yet")).font(text::title()).color(color::TEXT));
                ui.add_space(space::XS);
                ui.label(RichText::new(tr_ui("Press the hotkey in a game, play, and press it again.")).font(text::body()).color(color::TEXT_MUTED));
            });
        }
        ui.spacing_mut().item_spacing.y = space::SM;
        for listed in &shown {
            if entry(ui, listed) {
                state.pages.benchmarks.open(ui.ctx(), listed.clone());
            }
        }
        state.pages.benchmarks.shown = shown;
        ui.add_space(space::XL);
    });
    state.pages.benchmarks.game = game;
}

fn length(secs: f32) -> String {
    let secs = secs.round() as u32;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// 0 stands for too few pictures to tell.
fn fps(value: f32) -> String {
    if value > 0.0 { format!("{value:.0}") } else { "–".to_owned() }
}

/// One in the list. True when it was clicked.
fn entry(ui: &mut Ui, listed: &Listed) -> bool {
    const H: f32 = 64.0;
    const NUMBER_W: f32 = 96.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(r) {
        return resp.clicked();
    }
    let p = ui.painter();
    p.rect_filled(r, Rounding::same(radius::LG), if resp.hovered() { color::RAISED } else { color::SURFACE });
    let (first, second) = (r.top() + 22.0, r.top() + 43.0);
    let s = &listed.summary;
    let numbers = [(tr_ui("0.1% low"), s.low_01), (tr_ui("1% low"), s.low_1), (tr_ui("Average"), s.average)];
    for (i, (name, value)) in numbers.into_iter().enumerate() {
        let x = r.right() - space::XL - i as f32 * NUMBER_W;
        p.text(Pos2::new(x, first), Align2::RIGHT_CENTER, fps(value), text::title(), color::TEXT);
        p.text(Pos2::new(x, second), Align2::RIGHT_CENTER, name, text::caption(), color::TEXT_DIM);
    }
    let room = r.width() - space::XL * 2.0 - NUMBER_W * 3.0;
    let left = r.left() + space::XL;
    let name = widgets::fit(ui, &listed.game, text::title(), room);
    p.text(Pos2::new(left, first), Align2::LEFT_CENTER, name, text::title(), color::TEXT);
    let line = format!("{}  ·  {}", format_local_datetime(listed.began_unix), length(s.secs));
    let line = widgets::fit(ui, &line, text::body(), room);
    p.text(Pos2::new(left, second), Align2::LEFT_CENTER, line, text::body(), color::TEXT_DIM);
    resp.clicked()
}

// ---------------------------------------------------------------------------
// One benchmark
// ---------------------------------------------------------------------------

/// Returns whether it stays open.
fn result(ui: &mut Ui, state: &mut RewarpUiState, open: &Open) -> bool {
    let (listed, curves) = (&open.listed, open.curves.get().and_then(Option::as_ref));
    let mut stays = true;
    widgets::above_scroll(ui, |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)));
        if right.add(Button::secondary(tr_ui("Delete")).icon(icons::TRASH)).clicked() {
            state.pages.benchmarks.deleting = Some(listed.file.clone());
        }
        let room = right.min_rect().left() - r.left() - 48.0 - space::LG;
        let back = Rect::from_min_size(Pos2::new(r.left(), r.top() + 4.0), Vec2::splat(36.0));
        let resp = ui.interact(back, Id::new("benchmark_back"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr_ui("Back"));
        ui.painter().rect_filled(back, Rounding::same(radius::MD), if resp.hovered() { color::HOVER } else { color::RAISED });
        icons::paint(ui.painter(), back.center(), icons::BACK, 16.0, color::TEXT);
        stays = !resp.clicked();
        let left = r.left() + 48.0;
        ui.painter().text(Pos2::new(left, r.top()), Align2::LEFT_TOP, widgets::fit(ui, &listed.game, text::heading(), room), text::heading(), color::TEXT);
        let mut line = format!("{}  ·  {}", format_local_datetime(listed.began_unix), length(listed.summary.secs));
        if let Some(curves) = curves {
            if let Some((w, h)) = curves.size {
                line += &format!("  ·  {w}×{h}");
            }
            if !curves.card.is_empty() {
                line += &format!("  ·  {}", curves.card);
            }
        }
        let line = widgets::fit(ui, &line, text::body(), room);
        ui.painter().text(Pos2::new(left, r.bottom() + 1.5), Align2::LEFT_BOTTOM, line, text::body(), color::TEXT_MUTED);
    });
    ui.add_space(space::XL);
    widgets::page_scroll(ui, ("page_fps_result", &listed.file), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        figures(ui, &listed.summary);
        verdict(ui, &listed.summary);
        if let Some(curves) = curves {
            draw(ui, &listed.summary, curves);
        } else if open.curves.get().is_some() {
            ui.label(RichText::new(tr_ui("This benchmark cannot be read.")).font(text::body()).color(color::TEXT_MUTED));
        }
        details(ui, &listed.summary);
        ui.add_space(space::XL);
    });
    stays
}

/// The four numbers that matter most.
fn figures(ui: &mut Ui, s: &Summary) {
    const H: f32 = 108.0;
    let per_minute = s.stutters as f32 / (s.secs / 60.0).max(1.0 / 60.0);
    let all = [
        (tr_ui("Average"), fps(s.average), "FPS".to_owned()),
        (tr_ui("1% low"), fps(s.low_1), "FPS".to_owned()),
        (tr_ui("0.1% low"), fps(s.low_01), "FPS".to_owned()),
        (tr_ui("Stutters"), s.stutters.to_string(), format!("{per_minute:.1} {}", tr_ui("per minute"))),
    ];
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), H), Sense::hover());
    let w = (r.width() - space::MD * 3.0) / 4.0;
    for (i, (name, value, unit)) in all.into_iter().enumerate() {
        let tile = Rect::from_min_size(Pos2::new(r.left() + i as f32 * (w + space::MD), r.top()), Vec2::new(w, H));
        let p = ui.painter();
        p.rect_filled(tile, Rounding::same(radius::LG), color::SURFACE);
        let left = tile.left() + space::LG;
        p.text(Pos2::new(left, tile.top() + 24.0), Align2::LEFT_CENTER, name, text::body(), color::TEXT_MUTED);
        p.text(Pos2::new(left, tile.top() + 55.0), Align2::LEFT_CENTER, value, text::figure(), color::TEXT);
        let unit = widgets::fit(ui, &unit, text::caption(), w - space::LG * 2.0);
        p.text(Pos2::new(left, tile.top() + 86.0), Align2::LEFT_CENTER, unit, text::caption(), color::TEXT_DIM);
    }
    ui.add_space(space::MD);
}

/// What held the frame rate back, in a sentence.
fn verdict(ui: &mut Ui, s: &Summary) {
    let Some(limit) = s.limit() else {
        ui.add_space(space::XS);
        return;
    };
    let words = match limit {
        Limit::Card => tr_ui("Your graphics card is the limit. Lower graphics settings give you more FPS."),
        Limit::Other => tr_ui("Your graphics card has room left. The processor, the game or an FPS limit holds it back."),
    };
    egui::Frame::none().fill(color::SURFACE).rounding(Rounding::same(radius::LG)).inner_margin(egui::Margin::symmetric(space::LG, space::MD)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icons::paint(ui.painter(), icon.center(), icons::INFO, 16.0, color::TEXT_MUTED);
            ui.add(egui::Label::new(RichText::new(words).font(text::body()).color(color::TEXT)).wrap());
        });
    });
    ui.add_space(space::LG);
}

fn draw(ui: &mut Ui, s: &Summary, c: &Curves) {
    let one = |name, points| [Series { name, color: chart::FIRST, points }];
    charts::card(ui, tr_ui("Frame rate"), tr_ui("Higher is better. An even line feels smooth."), |ui| {
        charts::lines(ui, &one("FPS", &c.rates), "", s.secs, 0.0);
    });
    charts::card(ui, tr_ui("Frame times"), tr_ui("The slowest frame at each moment. Every spike is a stutter."), |ui| {
        charts::lines(ui, &one(tr_ui("Slowest"), &c.slowest), " ms", s.secs, 0.0);
    });
    charts::card(ui, tr_ui("Time at each frame rate"), tr_ui("The closer together, the steadier the game runs."), |ui| {
        charts::bars(ui, c.spread.0, &c.spread.1, "FPS", chart::FIRST);
    });
    let two = |cpu, gpu| [Series { name: tr_ui("Processor"), color: chart::SECOND, points: cpu }, Series { name: tr_ui("Graphics card"), color: chart::FIRST, points: gpu }];
    if !c.cpu.is_empty() || !c.gpu.is_empty() {
        charts::card(ui, tr_ui("Usage"), "", |ui| charts::lines(ui, &two(&c.cpu, &c.gpu), "%", s.secs, 100.0));
    }
    if !c.cpu_temperature.is_empty() || !c.gpu_temperature.is_empty() {
        charts::card(ui, tr_ui("Temperature"), "", |ui| charts::lines(ui, &two(&c.cpu_temperature, &c.gpu_temperature), "°", s.secs, 0.0));
    }
}

/// The rest of the numbers, for reading them off.
fn details(ui: &mut Ui, s: &Summary) {
    let ms = |value: f32| Some(format!("{value:.1} ms"));
    let with = |value: Option<f32>, unit: &str| value.map(|value| format!("{value:.0}{unit}"));
    let rows = [
        (tr_ui("Typical frame time"), ms(s.median_ms)),
        (tr_ui("95% of frames are faster than"), ms(s.p95_ms)),
        (tr_ui("99% of frames are faster than"), ms(s.p99_ms)),
        (tr_ui("Slowest frame"), ms(s.slowest_ms)),
        (tr_ui("Frames"), Some(s.frames.to_string())),
        (tr_ui("Processor usage"), with(s.cpu, "%")),
        (tr_ui("Graphics card usage"), with(s.gpu, "%")),
        (tr_ui("Processor temperature"), with(s.cpu_temperature, " °C")),
        (tr_ui("Graphics card temperature"), with(s.gpu_temperature, " °C")),
    ];
    charts::card(ui, tr_ui("All numbers"), tr_ui("Usage and temperatures are averages."), |ui| {
        for (name, value) in rows.into_iter().filter_map(|(name, value)| Some((name, value?))) {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            let p = ui.painter();
            p.hline(r.x_range(), r.top(), egui::Stroke::new(1.0_f32, color::LINE_SOFT));
            p.text(r.left_center(), Align2::LEFT_CENTER, name, text::body(), color::TEXT_MUTED);
            p.text(r.right_center(), Align2::RIGHT_CENTER, value, text::label(), color::TEXT);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str) -> Listed {
        Listed { file: name.into(), game: name.into(), began_unix: 0, summary: Summary::default() }
    }

    #[test]
    fn a_new_benchmark_opens_by_itself() {
        let ctx = egui::Context::default();
        let ready = |names: &[&str]| Some(Arc::new(OnceLock::from(names.iter().map(|n| listed(n)).collect::<Vec<_>>())));
        let mut page = Benchmarks { list: ready(&["old"]), ..Default::default() };
        page.look(&ctx, 7);
        assert!(page.open.is_none(), "it was saved before the page was looked at");
        assert_eq!(page.shown.len(), 1);
        page.look(&ctx, 8);
        page.list = ready(&["new", "old"]);
        page.look(&ctx, 8);
        assert_eq!(page.open.take().unwrap().listed.game, "new");
        page.look(&ctx, 8);
        assert!(page.open.is_none(), "only once");
        // The recorder was started again and counts from the start.
        page.look(&ctx, 0);
        assert!(!page.open_newest);
    }

    #[test]
    fn a_number_that_is_not_known_is_a_dash() {
        assert_eq!((fps(0.0), fps(143.6), length(192.4)), ("–".into(), "144".into(), "3:12".into()));
    }
}
