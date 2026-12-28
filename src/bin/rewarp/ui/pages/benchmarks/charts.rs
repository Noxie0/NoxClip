//! Curves and bars of a benchmark. The pointer shows the exact values.

use egui::{Align2, Color32, Margin, Painter, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Ui, Vec2};
use rewarp::ui_kit::theme::{color, radius, space, text};

const HEIGHT: f32 = 190.0;
/// Left of the plot, for the numbers of the scale, and under it.
const SCALE_W: f32 = 44.0;
const TIMES_H: f32 = 22.0;

pub(super) struct Series<'a> {
    pub(super) name: &'a str,
    pub(super) color: Color32,
    /// Seconds and value, in order.
    pub(super) points: &'a [(f32, f32)],
}

/// A card with a title and a line about what it shows.
pub(super) fn card(ui: &mut Ui, title: &str, about: &str, add: impl FnOnce(&mut Ui)) {
    let frame = egui::Frame::none().fill(color::SURFACE).rounding(Rounding::same(radius::LG)).inner_margin(Margin::same(space::XL));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(space::SM, 0.0);
        ui.label(RichText::new(title).font(text::title()).color(color::TEXT));
        if !about.is_empty() {
            ui.add_space(space::XS);
            ui.label(RichText::new(about).font(text::body()).color(color::TEXT_MUTED));
        }
        ui.add_space(space::LG);
        add(ui);
    });
    ui.add_space(space::LG);
}

/// Up to where a scale goes and how far its lines are apart: round numbers.
fn scale(most: f32) -> (f32, f32) {
    const LINES: f32 = 4.0;
    let rough = most.max(1.0) / LINES;
    let size = 10f32.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|n| n * size).find(|step| *step >= rough * 0.999).unwrap_or(rough);
    ((most.max(1.0) / step - 0.001).ceil() * step, step)
}

fn number(value: f32) -> String {
    if value.fract().abs() < 0.05 || value >= 100.0 { format!("{value:.0}") } else { format!("{value:.1}") }
}

fn clock(secs: f32) -> String {
    let secs = secs.round() as u32;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Seconds between the times under a chart, so that at most eight fit.
fn time_step(secs: f32) -> f32 {
    [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0].into_iter().find(|step| secs / step <= 8.0).unwrap_or(600.0)
}

/// The plot with its lines and their numbers. Returns where it is.
fn grid(ui: &mut Ui, top: f32, step: f32, unit: &str) -> (Rect, egui::Response) {
    let (all, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT + TIMES_H), Sense::hover());
    let plot = Rect::from_min_max(Pos2::new(all.left() + SCALE_W, all.top() + space::SM), Pos2::new(all.right(), all.top() + HEIGHT));
    let p = ui.painter();
    for line in 0..=(top / step).round() as u32 {
        let value = line as f32 * step;
        let y = plot.bottom() - value / top * plot.height();
        p.hline(plot.x_range(), y, Stroke::new(1.0_f32, if line == 0 { color::GREY_BUTTON } else { color::LINE_SOFT }));
        p.text(Pos2::new(plot.left() - space::SM, y), Align2::RIGHT_CENTER, format!("{}{unit}", number(value)), text::caption(), color::TEXT_DIM);
    }
    (plot, resp)
}

/// Values over time. Several series share one scale. `most`: at least up to
/// there, 100 for percent.
pub(super) fn lines(ui: &mut Ui, series: &[Series], unit: &str, secs: f32, most: f32) {
    let series: Vec<&Series> = series.iter().filter(|s| !s.points.is_empty()).collect();
    if series.is_empty() || secs <= 0.0 {
        return;
    }
    if series.len() > 1 {
        legend(ui, &series);
    }
    let highest = series.iter().flat_map(|s| s.points.iter()).map(|point| point.1).fold(most, f32::max);
    let (top, step) = scale(highest);
    let (plot, resp) = grid(ui, top, step, unit);
    let p = ui.painter().clone();
    let every = time_step(secs);
    for n in 0..=(secs / every) as u32 {
        let at = n as f32 * every;
        let x = plot.left() + at / secs * plot.width();
        // The first and last one stay inside.
        let align = if n == 0 { Align2::LEFT_BOTTOM } else if plot.right() - x < 16.0 { Align2::RIGHT_BOTTOM } else { Align2::CENTER_BOTTOM };
        p.text(Pos2::new(x, plot.bottom() + TIMES_H), align, clock(at), text::caption(), color::TEXT_DIM);
    }
    let place = |point: &(f32, f32)| Pos2::new(plot.left() + (point.0 / secs).min(1.0) * plot.width(), plot.bottom() - point.1 / top * plot.height());
    for s in &series {
        if let [one] = s.points {
            p.circle_filled(place(one), 4.0, s.color);
        }
        p.add(Shape::line(s.points.iter().map(place).collect(), Stroke::new(2.0_f32, s.color)));
    }
    let Some(pointer) = resp.hover_pos().filter(|at| plot.expand(space::SM).contains(*at)) else { return };
    let at = ((pointer.x - plot.left()) / plot.width()).clamp(0.0, 1.0) * secs;
    let found: Vec<(&Series, (f32, f32))> = series.iter().filter_map(|s| Some((*s, nearest(s.points, at)?))).collect();
    let Some((_, first)) = found.first() else { return };
    let x = place(first).x;
    p.vline(x, plot.y_range(), Stroke::new(1.0_f32, color::TEXT_DIM));
    for (s, point) in &found {
        p.circle(place(point), 4.0, s.color, Stroke::new(2.0_f32, color::SURFACE));
    }
    let rows: Vec<_> = found.iter().map(|(s, point)| (Some(s.color), format!("{}  {}{unit}", s.name, number(point.1)))).collect();
    note(&p, plot, x, &clock(first.0), &rows);
}

fn nearest(points: &[(f32, f32)], at: f32) -> Option<(f32, f32)> {
    let after = points.partition_point(|point| point.0 < at);
    let around = points[after.saturating_sub(1)..points.len().min(after + 1)].iter().copied();
    around.min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()))
}

fn legend(ui: &mut Ui, series: &[&Series]) {
    ui.horizontal(|ui| {
        for s in series {
            let (dot, _) = ui.allocate_exact_size(Vec2::new(12.0, 16.0), Sense::hover());
            ui.painter().hline(dot.x_range(), dot.center().y, Stroke::new(3.0_f32, s.color));
            ui.label(RichText::new(s.name).font(text::body()).color(color::TEXT_MUTED));
            ui.add_space(space::SM);
        }
    });
    ui.add_space(space::SM);
}

/// How much of the time each step took: (from, percent).
pub(super) fn bars(ui: &mut Ui, step: u32, bars: &[(u32, f32)], unit: &str, fill: Color32) {
    if bars.is_empty() {
        return;
    }
    let (top, lines) = scale(bars.iter().map(|bar| bar.1).fold(0.0, f32::max));
    let (plot, resp) = grid(ui, top, lines, "%");
    let p = ui.painter().clone();
    let room = plot.width() / bars.len() as f32;
    let width = (room - 2.0).clamp(1.0, 48.0);
    let hovered = resp.hover_pos().filter(|at| plot.expand(space::SM).contains(*at)).map(|at| (((at.x - plot.left()) / room).max(0.0) as usize).min(bars.len() - 1));
    // Every so many get their number, or they would run into each other.
    let each = (44.0 / room).ceil().max(1.0) as usize;
    for (i, (from, share)) in bars.iter().enumerate() {
        let x = plot.left() + (i as f32 + 0.5) * room;
        let height = share / top * plot.height();
        let bar = Rect::from_min_max(Pos2::new(x - width / 2.0, plot.bottom() - height), Pos2::new(x + width / 2.0, plot.bottom()));
        let round = 4f32.min(width / 2.0).min(height);
        let fill = if hovered.is_some_and(|h| h != i) { fill.gamma_multiply(0.55) } else { fill };
        p.rect_filled(bar, Rounding { nw: round, ne: round, sw: 0.0, se: 0.0 }, fill);
        if i % each == 0 {
            p.text(Pos2::new(x, plot.bottom() + TIMES_H), Align2::CENTER_BOTTOM, from, text::caption(), color::TEXT_DIM);
        }
    }
    if let Some(i) = hovered {
        let (from, share) = bars[i];
        // What is faster than the last step is in it.
        let range = if i + 1 == bars.len() { format!("{from}+ {unit}") } else { format!("{from}–{} {unit}", from + step - 1) };
        note(&p, plot, plot.left() + (i as f32 + 0.5) * room, &range, &[(None, format!("{share:.1}%"))]);
    }
}

/// The values at the pointer, on whichever side there is room.
fn note(p: &Painter, plot: Rect, x: f32, title: &str, rows: &[(Option<Color32>, String)]) {
    let title = p.layout_no_wrap(title.to_owned(), text::caption(), color::TEXT_MUTED);
    let rows: Vec<_> = rows.iter().map(|(dot, words)| (*dot, p.layout_no_wrap(words.clone(), text::label(), color::TEXT))).collect();
    const DOT: f32 = 14.0;
    const ROW: f32 = 18.0;
    let widest = rows.iter().map(|(dot, g)| g.size().x + if dot.is_some() { DOT } else { 0.0 }).fold(title.size().x, f32::max);
    let size = Vec2::new(widest + space::MD * 2.0, ROW * (rows.len() + 1) as f32 + space::SM * 2.0);
    let left = if x + space::MD + size.x > plot.right() { x - space::MD - size.x } else { x + space::MD };
    let back = Rect::from_min_size(Pos2::new(left, plot.top()), size);
    p.rect(back, Rounding::same(radius::MD), color::MENU, Stroke::new(1.0_f32, color::MENU_EDGE));
    let mut at = back.min + Vec2::new(space::MD, space::SM);
    p.galley(at, title, color::TEXT_MUTED);
    for (dot, words) in rows {
        at.y += ROW;
        let mut x = at.x;
        if let Some(dot) = dot {
            p.circle_filled(Pos2::new(x + 4.0, at.y + words.size().y / 2.0), 4.0, dot);
            x += DOT;
        }
        p.galley(Pos2::new(x, at.y), words, color::TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_round_and_hold_everything() {
        assert_eq!(scale(143.0), (150.0, 50.0));
        assert_eq!(scale(100.0), (100.0, 25.0));
        assert_eq!(scale(0.0).0, 1.0);
        for most in [0.3, 7.0, 16.7, 61.0, 240.0, 999.0, 4_321.0] {
            let (top, step) = scale(most);
            assert!(top >= most * 0.999 && (2.0..=5.0).contains(&(top / step).round()), "{most}: {top} by {step}");
        }
    }

    #[test]
    fn the_nearest_point_is_found() {
        let points = [(0.0, 1.0), (1.0, 2.0), (4.0, 3.0)];
        assert_eq!(nearest(&points, 0.4), Some((0.0, 1.0)));
        assert_eq!(nearest(&points, 2.9), Some((4.0, 3.0)));
        assert_eq!(nearest(&points, 99.0), Some((4.0, 3.0)));
        assert_eq!(nearest(&[], 1.0), None);
    }

    #[test]
    fn times_under_a_chart_do_not_crowd() {
        for secs in [3.0, 45.0, 200.0, 3_600.0] {
            assert!(secs / time_step(secs) <= 8.0);
        }
        assert_eq!((clock(61.2), number(16.66), number(144.4)), ("1:01".into(), "16.7".into(), "144".into()));
    }
}
