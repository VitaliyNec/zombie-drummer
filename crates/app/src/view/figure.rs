//! Фигуры из путей SVG: разбор, спрямление кривых и закраска. Умеет ровно то, что есть в рисунке
//! барабанщика: `M`, `L`, `H`, `V`, `Q`, `A` без наклона и `Z`.

use eframe::egui::epaint::{Mesh, PathShape};
use eframe::egui::{Color32, Pos2, Shape, Stroke, pos2, vec2};

/// Сколько отрезков заменяет четверть дуги и кривую.
const SMOOTH: usize = 10;

/// Замкнутая фигура или ломаная в координатах рисунка.
#[derive(Clone, Debug)]
pub struct Figure {
    outline: Vec<Pos2>,
    triangles: Vec<[u32; 3]>,
}

impl Figure {
    /// Фигура из одного пути.
    pub fn new(path: &str) -> Self {
        let outline = Self::lines(path).into_iter().next().unwrap_or_default();
        Self {
            triangles: triangulate(&outline),
            outline,
        }
    }

    /// Ломаные пути, по одной на каждую команду `M`.
    pub fn lines(path: &str) -> Vec<Vec<Pos2>> {
        let mut pen = Pen::default();
        let starts = path
            .char_indices()
            .filter(|(_, c)| c.is_ascii_alphabetic())
            .map(|(i, _)| i)
            .chain([path.len()])
            .collect::<Vec<_>>();
        for range in starts.windows(2) {
            let (command, numbers) = path[range[0]..range[1]].split_at(1);
            let numbers: Vec<f32> = numbers
                .split([' ', ','])
                .filter_map(|n| n.parse().ok())
                .collect();
            pen.draw(command, &numbers);
        }
        pen.lines
    }

    /// Закрашивает фигуру. У сетки треугольников нет сглаживания, поэтому край обводится тонкой
    /// линией того же цвета.
    pub fn filled(&self, place: impl Fn(Pos2) -> Pos2, color: Color32) -> Shape {
        let outline: Vec<Pos2> = self.outline.iter().map(|&p| place(p)).collect();
        let mut mesh = Mesh::default();
        for &point in &outline {
            mesh.colored_vertex(point, color);
        }
        for &[a, b, c] in &self.triangles {
            mesh.add_triangle(a, b, c);
        }
        let edge = PathShape::closed_line(outline, Stroke::new(0.8, color));
        Shape::Vec(vec![Shape::mesh(mesh), edge.into()])
    }
}

#[derive(Default)]
struct Pen {
    lines: Vec<Vec<Pos2>>,
    at: Pos2,
}

impl Pen {
    fn draw(&mut self, command: &str, n: &[f32]) {
        match (command, n) {
            ("M", &[x, y]) => {
                self.lines.push(Vec::new());
                self.to(pos2(x, y));
            }
            ("L", points) => {
                for p in points.as_chunks::<2>().0 {
                    self.to(pos2(p[0], p[1]));
                }
            }
            ("H", &[x]) => self.to(pos2(x, self.at.y)),
            ("V", &[y]) => self.to(pos2(self.at.x, y)),
            ("Q", curves) => {
                for &[cx, cy, x, y] in curves.as_chunks::<4>().0 {
                    let (from, middle, end) = (self.at, pos2(cx, cy), pos2(x, y));
                    for i in 1..=SMOOTH {
                        let t = i as f32 / SMOOTH as f32;
                        self.to(from.lerp(middle, t).lerp(middle.lerp(end, t), t));
                    }
                }
            }
            ("A", &[rx, ry, _, large, sweep, x, y]) => {
                self.arc(rx, ry, large != 0.0, sweep != 0.0, pos2(x, y));
            }
            // `Z`: фигуры и так замкнуты
            _ => {}
        }
    }

    fn to(&mut self, point: Pos2) {
        self.at = point;
        if let Some(line) = self.lines.last_mut() {
            line.push(point);
        }
    }

    /// Дуга между двумя точками: приложение F.6.5 к SVG 1.1, наклон нулевой.
    fn arc(&mut self, rx: f32, ry: f32, large: bool, sweep: bool, end: Pos2) {
        let half = (self.at - end) / 2.0;
        let (x, y) = (half.x / rx, half.y / ry);
        let far = (x * x + y * y).max(f32::EPSILON);
        // Радиусы, которых не хватает до второй точки, растягиваются
        let grow = far.sqrt().max(1.0);
        let (rx, ry, x, y) = (rx * grow, ry * grow, x / grow, y / grow);
        let far = x * x + y * y;
        let side = if large == sweep { -1.0 } else { 1.0 };
        let k = side * ((1.0 - far).max(0.0) / far).sqrt();
        let (cx, cy) = (k * y, -k * x);
        let middle = self.at + (end - self.at) / 2.0;
        let center = middle + vec2(cx * rx, cy * ry);
        let from = (y - cy).atan2(x - cx);
        let mut turn = (-y - cy).atan2(-x - cx) - from;
        let full = std::f32::consts::TAU;
        if sweep && turn < 0.0 {
            turn += full;
        } else if !sweep && turn > 0.0 {
            turn -= full;
        }
        let steps = (turn.abs() / full * 4.0 * SMOOTH as f32).ceil().max(1.0) as usize;
        for i in 1..=steps {
            let angle = from + turn * i as f32 / steps as f32;
            self.to(center + vec2(rx * angle.cos(), ry * angle.sin()));
        }
    }
}

/// Режет многоугольник на треугольники, отрезая «уши». Для десятков вершин этого хватает.
fn triangulate(outline: &[Pos2]) -> Vec<[u32; 3]> {
    let mut left: Vec<usize> = (0..outline.len()).collect();
    left.dedup_by(|a, b| outline[*a].distance(outline[*b]) < 1e-3);
    let turn = |a: usize, b: usize, c: usize| {
        let (u, v) = (outline[b] - outline[a], outline[c] - outline[a]);
        u.x * v.y - u.y * v.x
    };
    let area: f32 = (1..left.len().saturating_sub(1))
        .map(|i| turn(left[0], left[i], left[i + 1]))
        .sum();
    let sign = area.signum();
    let mut triangles = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            turn(a, b, c) * sign >= 0.0
                && left
                    .iter()
                    .filter(|&&p| p != a && p != b && p != c)
                    .all(|&p| {
                        [(a, b), (b, c), (c, a)]
                            .iter()
                            .any(|&(from, to)| turn(from, to, p) * sign < 0.0)
                    })
        });
        // Не нашлось: фигура пересекает сама себя, остаток не рисуем
        let Some(i) = ear else { return triangles };
        let ear = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
        triangles.push(ear.map(|p| p as u32));
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        triangles.push([a, b, c].map(|p| p as u32));
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(figure: &Figure) -> f32 {
        let p = &figure.outline;
        figure
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| p[i as usize]);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn a_concave_figure_is_filled_exactly() {
        let corner = Figure::new("M0 0H4V1H1V4H0Z");
        assert!((area(&corner) - 7.0).abs() < 1e-4, "{}", area(&corner));
    }

    #[test]
    fn arcs_have_the_right_size_and_side() {
        // Полукруг радиуса 10 под линией и над ней
        for (path, side) in [
            ("M0 0A10 10 0 0 0 20 0Z", 1.0),
            ("M0 0A10 10 0 0 1 20 0Z", -1.0),
        ] {
            let half = Figure::new(path);
            assert!((area(&half) - 157.08).abs() < 1.5, "{}", area(&half));
            let lowest = half
                .outline
                .iter()
                .map(|p| p.y * side)
                .fold(f32::MIN, f32::max);
            assert!((lowest - 10.0).abs() < 0.05, "{lowest}");
        }
    }

    #[test]
    fn every_command_moves_the_pen() {
        let lines = Figure::lines("M1 2L3 4V9M5 5Q6 6 7 5");
        assert_eq!(lines[0], [pos2(1.0, 2.0), pos2(3.0, 4.0), pos2(3.0, 9.0)]);
        assert_eq!((lines.len(), lines[1].last()), (2, Some(&pos2(7.0, 5.0))));
    }
}
