//! Рисунок барабанщика. Все размеры и пути из `drummer.js`, поза из [`super::pose`].

use eframe::egui::epaint::{EllipseShape, PathShape};
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use zd_core::song::{Event, Score};
use zd_core::time::{BEATS, CyclePos};

use super::figure::Figure;
use super::pose::{Arm, CYMBALS, Pose};
use super::theme::Palette;

/// Видимая часть рисунка: `viewBox` из `drummer.js`.
const SCENE: Rect = Rect {
    min: pos2(28.0, 14.0),
    max: pos2(612.0, 380.0),
};
pub const ASPECT: f32 = 584.0 / 366.0;

pub const OUTLINE: Color32 = Color32::from_rgb(27, 15, 17);
const SKIN: Color32 = Color32::from_rgb(230, 168, 130);
const HAIR: Color32 = Color32::from_rgb(42, 21, 18);
pub const GOLD: Color32 = Color32::from_rgb(243, 197, 82);
pub const OLD_GOLD: Color32 = Color32::from_rgb(200, 143, 34);
pub const SHELL: Color32 = Color32::WHITE;
pub const SHELL_SHADE: Color32 = Color32::from_rgb(227, 205, 208);
const HEAD: Color32 = Color32::from_rgb(255, 247, 238);
const FLASH: Color32 = Color32::from_rgb(255, 176, 32);
const STICK: Color32 = Color32::from_rgb(255, 224, 166);

/// Удары предыдущего, текущего и следующего кругов в долях текущего.
pub fn around(score: &Score, cycle: usize) -> Vec<Event> {
    [-1_isize, 0, 1]
        .into_iter()
        .filter_map(|d| Some((d, score.get(cycle.checked_add_signed(d)?)?)))
        .flat_map(|(d, cycle)| {
            let shift = d as f64 * BEATS as f64;
            cycle.events.iter().map(move |e| Event {
                at: CyclePos(e.at.0 + shift),
                ..*e
            })
        })
        .collect()
}

/// Барабан на стойке.
struct Drum {
    shell: Figure,
    shade: Figure,
    rim: Vec<Pos2>,
    head: Pos2,
    size: Vec2,
}

impl Drum {
    fn new(x: f32, y: f32, rx: f32, h: f32) -> Self {
        let ry = rx * 0.24;
        let (left, right, low) = (x - rx, x + rx, y + h);
        let rim = format!("M{left} {low}A{rx} {ry} 0 0 0 {right} {low}");
        Self {
            shell: Figure::new(&format!(
                "M{left} {y}V{low}A{rx} {ry} 0 0 0 {right} {low}V{y}Z"
            )),
            shade: Figure::new(&format!(
                "M{} {}V{}A{rx} {ry} 0 0 0 {right} {low}V{y}Z",
                x + rx * 0.3,
                y + ry * 0.9,
                low + ry * 0.95
            )),
            rim: Figure::lines(&rim).remove(0),
            head: pos2(x, y),
            size: vec2(rx, ry),
        }
    }
}

/// Неподвижные части рисунка. Разбираются один раз при запуске.
pub struct Scene {
    shirt: Figure,
    neck: Figure,
    neck_shade: Figure,
    back_hair: Figure,
    face: Figure,
    front_hair: Figure,
    brows: Vec<Vec<Pos2>>,
    mouth: Vec<Vec<Pos2>>,
    kick_shade: Figure,
    kick_legs: Vec<Vec<Pos2>>,
    tom_rods: Vec<Vec<Pos2>>,
    floor_rods: Vec<Vec<Pos2>>,
    snare_rods: Vec<Vec<Pos2>>,
    /// В порядке [`super::pose::DRUMS`].
    drums: [Drum; 4],
}

impl Scene {
    pub fn new() -> Self {
        Self {
            shirt: Figure::new(
                "M276 126Q320 106 364 126Q384 134 380 160L370 300H270L260 160Q256 134 276 126Z",
            ),
            neck: Figure::new("M306 96H334V122Q320 134 306 122Z"),
            neck_shade: Figure::new("M322 116V122Q320 134 334 122V104Z"),
            back_hair: Figure::new(
                "M288 60Q284 22 321 22Q358 22 353 62Q358 88 350 104L342 74H298L291 104Q284 86 288 60Z",
            ),
            face: Figure::new(
                "M296 58Q296 40 320 40Q344 40 344 58V76Q342 100 320 104Q298 100 296 76Z",
            ),
            front_hair: Figure::new(
                "M294 62Q300 40 326 46Q340 48 347 64Q352 34 320 30Q288 32 294 62Z",
            ),
            brows: Figure::lines("M304 61H315M326 61H337"),
            mouth: Figure::lines("M312 88Q320 93 328 88"),
            kick_shade: Figure::new("M315 234A64 64 0 0 1 315 362A84 84 0 0 0 315 234Z"),
            kick_legs: Figure::lines("M252 346L238 372M378 346L392 372"),
            tom_rods: Figure::lines("M262 222V240M368 222V240"),
            floor_rods: Figure::lines("M118 330V372M214 330V372"),
            snare_rods: Figure::lines("M446 290V340L420 372M446 340L472 372"),
            drums: [
                Drum::new(262.0, 196.0, 50.0, 40.0),
                Drum::new(368.0, 196.0, 45.0, 34.0),
                Drum::new(166.0, 260.0, 56.0, 84.0),
                Drum::new(446.0, 262.0, 47.0, 24.0),
            ],
        }
    }

    pub fn paint(&self, painter: &Painter, area: Rect, pose: &Pose, palette: &Palette) {
        let brush = Brush {
            painter,
            origin: area.min,
            scale: area.width() / SCENE.width(),
        };
        brush.ellipse(pos2(320.0, 372.0), vec2(286.0, 9.0), 0.0, palette.floor);
        for (cymbal, tilt) in CYMBALS.iter().zip(pose.tilts) {
            let (at, rx) = (cymbal.center, cymbal.radius);
            brush.line(&[at, pos2(cymbal.base, 372.0)], 4.0, palette.rod);
            let part = |dy: f32, size: Vec2, color| {
                let center = turned(at + vec2(0.0, dy), at, tilt);
                brush.ellipse(center, size, tilt, color);
            };
            part(3.0, vec2(rx, rx * 0.15), OLD_GOLD);
            part(0.0, vec2(rx, rx * 0.15), GOLD);
            part(-3.0, vec2(rx * 0.2, rx * 0.07), OLD_GOLD);
        }
        self.body(&brush, pose);
        for arm in [&pose.left, &pose.right] {
            brush.line(&[arm.shoulder, arm.elbow], 27.0, OUTLINE);
            brush.line(&[arm.elbow, arm.wrist], 17.0, SKIN);
        }
        self.kick(&brush, pose, palette);
        let [tom_low, tom_high, floor, snare] = &self.drums;
        let [low_flash, high_flash, floor_flash, snare_flash] = pose.flashes;
        brush.lines(&self.tom_rods, 4.0, palette.rod);
        brush.drum(tom_low, low_flash);
        brush.drum(tom_high, high_flash);
        brush.lines(&self.floor_rods, 4.0, palette.rod);
        brush.drum(floor, floor_flash);
        brush.lines(&self.snare_rods, 4.0, palette.rod);
        brush.drum(snare, snare_flash);
        hat(&brush, pose, palette);
        for arm in [&pose.left, &pose.right] {
            stick(&brush, arm);
        }
    }

    fn body(&self, brush: &Brush<'_>, pose: &Pose) {
        let body = |p: Pos2| p + pose.body;
        brush.figure(&self.shirt, body, OUTLINE);
        brush.figure(&self.neck, body, SKIN);
        brush.figure(&self.neck_shade, body, Color32::from_rgb(201, 138, 102));
        let head = |p: Pos2| turned(p, pos2(320.0, 104.0), pose.turn) + pose.head + pose.body;
        brush.figure(&self.back_hair, head, HAIR);
        brush.figure(&self.face, head, SKIN);
        brush.figure(&self.front_hair, head, HAIR);
        for eye in [pos2(310.0, 70.0), pos2(331.0, 70.0)] {
            brush.circle(head(eye), 3.2, HAIR);
        }
        for (lines, color) in [
            (&self.brows, HAIR),
            (&self.mouth, Color32::from_rgb(141, 74, 53)),
        ] {
            for line in lines {
                let line: Vec<Pos2> = line.iter().map(|&p| head(p)).collect();
                brush.line(&line, 3.0, color);
            }
        }
    }

    fn kick(&self, brush: &Brush<'_>, pose: &Pose, palette: &Palette) {
        let at = pos2(315.0, 298.0);
        brush.circle(at, 76.0, SHELL);
        brush.circle(at, 64.0 - pose.kick_dent, HEAD);
        let shade = Color32::from_rgb(236, 217, 213);
        brush.figure(&self.kick_shade, |p| p, shade);
        brush.circle(at, 64.0, FLASH.gamma_multiply(pose.kick_flash));
        brush.ring(at, Vec2::splat(76.0), 5.0);
        brush.ring(at, Vec2::splat(64.0), 3.0);
        brush.lines(&self.kick_legs, 4.0, palette.rod);
    }
}

fn hat(brush: &Brush<'_>, pose: &Pose, palette: &Palette) {
    let at = pos2(540.0, 214.0);
    brush.line(&[at, pos2(540.0, 372.0)], 4.0, palette.rod);
    brush.ellipse(pos2(540.0, 224.0), vec2(46.0, 7.0), 0.0, OLD_GOLD);
    let part = |dy: f32, size: Vec2, color| {
        let center = turned(at + vec2(0.0, dy), at, pose.hat_tilt);
        brush.ellipse(
            center - vec2(0.0, pose.hat_lift),
            size,
            pose.hat_tilt,
            color,
        );
    };
    part(3.0, vec2(46.0, 7.0), OLD_GOLD);
    part(0.0, vec2(46.0, 7.0), GOLD);
    part(-3.0, vec2(9.0, 3.4), OLD_GOLD);
}

fn stick(brush: &Brush<'_>, arm: &Arm) {
    // Палочка чуть выступает из кулака
    let butt = arm.tip + (arm.wrist - arm.tip) * 1.12;
    brush.line(&[butt, arm.tip], 5.5, STICK);
    brush.circle(arm.wrist, 11.5, SKIN);
}

/// Поворот вокруг `center` по часовой стрелке, как в SVG.
fn turned(point: Pos2, center: Pos2, degrees: f32) -> Pos2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let d = point - center;
    center + vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
}

/// Рисует в координатах сцены.
struct Brush<'a> {
    painter: &'a Painter,
    origin: Pos2,
    scale: f32,
}

impl Brush<'_> {
    fn place(&self, point: Pos2) -> Pos2 {
        self.origin + (point - SCENE.min) * self.scale
    }

    fn figure(&self, figure: &Figure, moved: impl Fn(Pos2) -> Pos2, color: Color32) {
        self.painter
            .add(figure.filled(|p| self.place(moved(p)), color));
    }

    fn circle(&self, at: Pos2, radius: f32, color: Color32) {
        self.painter
            .circle_filled(self.place(at), radius * self.scale, color);
    }

    fn ellipse(&self, at: Pos2, size: Vec2, degrees: f32, color: Color32) {
        self.painter.add(EllipseShape {
            angle: degrees.to_radians(),
            ..EllipseShape::filled(self.place(at), size * self.scale, color)
        });
    }

    fn ring(&self, at: Pos2, size: Vec2, width: f32) {
        let stroke = Stroke::new(width * self.scale, OUTLINE);
        let (center, size) = (self.place(at), size * self.scale);
        if size.x == size.y {
            // У круга край ровнее, чем у эллипса
            self.painter.circle_stroke(center, size.x, stroke);
            return;
        }
        self.painter.add(EllipseShape::stroke(center, size, stroke));
    }

    /// Ломаная с круглыми концами и сгибами.
    fn line(&self, points: &[Pos2], width: f32, color: Color32) {
        let width = width * self.scale;
        let points: Vec<Pos2> = points.iter().map(|&p| self.place(p)).collect();
        for &end in [points.first(), points.last()].into_iter().flatten() {
            self.painter.circle_filled(end, width / 2.0, color);
        }
        self.painter
            .add(PathShape::line(points, Stroke::new(width, color)));
    }

    fn lines(&self, lines: &[Vec<Pos2>], width: f32, color: Color32) {
        for line in lines {
            self.line(line, width, color);
        }
    }

    fn drum(&self, drum: &Drum, flash: f32) {
        self.figure(&drum.shell, |p| p, SHELL);
        self.figure(&drum.shade, |p| p, SHELL_SHADE);
        let rim: Vec<Pos2> = drum.rim.iter().map(|&p| self.place(p)).collect();
        let stroke = Stroke::new(5.0 * self.scale, OUTLINE);
        self.painter.add(Shape::line(rim, stroke));
        self.ellipse(drum.head, drum.size, 0.0, HEAD);
        self.ellipse(drum.head, drum.size, 0.0, FLASH.gamma_multiply(flash));
        self.ring(drum.head, drum.size, 5.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_goes_clockwise_like_in_svg() {
        let turned = turned(pos2(11.0, 5.0), pos2(10.0, 5.0), 90.0);
        assert!(turned.distance(pos2(10.0, 6.0)) < 1e-5, "{turned:?}");
    }
}
