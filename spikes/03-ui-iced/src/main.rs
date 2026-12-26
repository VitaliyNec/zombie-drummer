//! Пробник 3б: та же сцена на iced. Запуск: ui-iced.exe [масштаб]. Закроется сам через 23 с.
use common::{BARS, CHORDS, LANES, Meter, arms};
use iced::{Color, Element, Fill, Point, Rectangle, Renderer, Size, Subscription, Theme, mouse, window};
use iced::widget::canvas::{self, Cache, Canvas, Frame, Geometry, Path, Stroke, Text};

const INK: Color = Color::from_rgb8(27, 15, 17);
const HIT: Color = Color::from_rgb8(200, 30, 45);
const RED: Color = Color::from_rgb8(176, 24, 38);
const SKIN: Color = Color::from_rgb8(230, 168, 130);

struct App { meter: Meter, beat: Option<f32>, last: f32, board: Cache }
#[derive(Debug, Clone)]
struct Tick;

fn line(f: &mut Frame, a: Point, b: Point, width: f32, color: Color) {
    f.stroke(&Path::line(a, b), Stroke::default().with_width(width).with_color(color));
}
fn text(f: &mut Frame, s: String, at: Point, size: f32, color: Color) {
    f.fill_text(Text { content: s, position: at, size: size.into(), color, ..Text::default() });
}

fn board(f: &mut Frame, area: Rectangle) {
    let (bar_w, row) = ((area.width - 70.0) / 4.0, (area.height - 30.0) / 6.0);
    for (l, name) in LANES.iter().enumerate() {
        text(f, (*name).into(), Point::new(area.x, area.y + 30.0 + (l as f32 + 0.5) * row - 9.0), 15.0, INK);
    }
    for (b, lanes) in BARS.iter().enumerate() {
        let x0 = area.x + 70.0 + b as f32 * bar_w;
        let cell = (bar_w - 10.0) / 16.0;
        text(f, CHORDS[b].into(), Point::new(x0, area.y), 20.0, INK);
        for (l, steps) in lanes.iter().enumerate() {
            let y0 = area.y + 30.0 + l as f32 * row;
            let shade = if l % 2 == 0 { Color::from_rgb8(238, 238, 238) } else { Color::from_rgb8(250, 250, 250) };
            f.fill_rectangle(Point::new(x0, y0), Size::new(cell * 16.0, row), shade);
            for (s, ch) in steps.chars().enumerate() {
                let c = Point::new(x0 + (s as f32 + 0.5) * cell, y0 + row / 2.0);
                let r = if ch.is_uppercase() { 5.5 } else { 4.5 };
                let x = x0 + s as f32 * cell;
                line(f, Point::new(x, y0), Point::new(x, y0 + row), if s % 4 == 0 { 1.3 } else { 0.4 }, Color::from_rgb8(150, 150, 150));
                match (ch, l) {
                    ('.', _) => {}
                    ('o' | 'O', _) => f.stroke(&Path::circle(c, r), Stroke::default().with_width(1.8).with_color(INK)),
                    (_, 0 | 1) => for d in [1.0, -1.0] { line(f, Point::new(c.x - r, c.y - r * d), Point::new(c.x + r, c.y + r * d), 1.8, HIT); },
                    _ => f.fill(&Path::circle(c, r), HIT),
                }
            }
        }
    }
}

impl canvas::Program<Tick> for App {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        common::drawn();
        let half = bounds.height / 2.0;
        let area = Rectangle { x: 20.0, y: half + 20.0, width: bounds.width - 40.0, height: half - 40.0 };
        let grid = self.board.draw(renderer, bounds.size(), |f| board(f, area));
        let mut f = Frame::new(renderer, bounds.size());
        let (beat, bar_w) = (self.last, (area.width - 70.0) / 4.0);
        let x = area.x + 70.0 + (beat / 4.0).floor() * bar_w + (beat % 4.0) / 4.0 * (bar_w - 10.0);
        line(&mut f, Point::new(x, area.y + 30.0), Point::new(x, area.y + area.height), 3.0, HIT);
        f.fill_rectangle(Point::ORIGIN, Size::new(bounds.width, half), RED);
        text(&mut f, "Барабаны к Zombie".into(), Point::new(24.0, 24.0), 32.0, Color::WHITE);
        text(&mut f, format!("Держу твой темп. Доля {}", (beat % 4.0) as u32 + 1), Point::new(24.0, 80.0), 18.0, Color::WHITE);
        let at = |q: [f32; 2]| Point::new(q[0] * bounds.width, q[1] * half);
        f.fill(&Path::circle(at([0.5, 0.18]), 30.0), SKIN);
        f.fill_rectangle(at([0.42, 0.26]), Size::new(bounds.width * 0.16, half * 0.44), INK);
        for [shoulder, elbow, wrist, tip] in arms(beat) {
            line(&mut f, at(shoulder), at(elbow), 24.0, INK);
            line(&mut f, at(elbow), at(wrist), 16.0, SKIN);
            line(&mut f, at(wrist), at(tip), 5.0, Color::from_rgb8(255, 224, 166));
        }
        vec![grid, f.into_geometry()]
    }
}

fn main() -> iced::Result {
    let boot = || App { meter: Meter::new("iced"), beat: Some(0.0), last: 0.0, board: Cache::new() };
    let update = |app: &mut App, _: Tick| { app.beat = app.meter.tick(); app.last = app.beat.unwrap_or(app.last); };
    fn view(app: &App) -> Element<'_, Tick> { Canvas::new(app).width(Fill).height(Fill).into() }
    iced::application(boot, update, view)
        .title(|_: &App| "Пробник iced".to_owned())
        .subscription(|app: &App| if app.beat.is_some() { window::frames().map(|_| Tick) } else { Subscription::none() })
        .scale_factor(|_: &App| common::scale())
        .antialiasing(true)
        .window_size((1280.0, 900.0))
        .run()
}
