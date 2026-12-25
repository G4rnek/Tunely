//! Tryb zimowy: w ramce z treścią pada śnieg i zbiera się w zaspę przy dolnej krawędzi.
//! Kursor przesuwany po śniegu odgarnia go i toczy przed sobą kulkę, która od tego rośnie (bez klikania).
//! Kliknięcie bierze kulę do ręki, drugie ją odkłada albo rzuca; kula na kuli to bałwan.
//! Położenia są liczone od lewego górnego rogu ramki.

use super::theme::radius;
use eframe::egui::{self, Color32, Id, LayerId, Order, Pos2, Rect, Sense, Shape, Stroke, Vec2};

/// Szerokość kolumny zaspy.
const COL: f32 = 4.0;
/// Wysokość zaspy na środku ramki (z nierównościami, patrz `limit`).
const DEEP: f32 = 20.0;
/// Tyle śniegu zostaje tam, gdzie przejechał kursor.
const CRUST: f32 = 1.5;
/// O tyle na sekundę zaspa rośnie sama; świeżo odgarnięte miejsce zarasta w niecałą minutę.
const REFILL: f32 = 0.4;
const START_R: f32 = 9.0;
const MAX_R: f32 = 32.0;
const MAX_BALLS: usize = 24;
/// Jaka część odgarniętego śniegu trafia do kuli (reszta się ubija).
const PACK: f32 = 0.15;
/// Tyle śniegu (w pikselach kwadratowych) trzeba odgarnąć, żeby powstała nowa kulka.
const SEED: f32 = 450.0;
/// Największy rozpęd kuli pchanej kursorem; mały, żeby nie uciekała spod ręki, zanim się ją złapie.
const PUSH: f32 = 90.0;
/// O tyle pikseli od brzegu kuli da się ją jeszcze złapać.
const REACH: f32 = 10.0;
const GRAVITY: f32 = 900.0;
/// Przy takiej prędkości uderzenia kula (każdej wielkości) się rozsypuje.
const BREAK: f32 = 380.0;
/// Bok kafelka z ziarnem śniegu.
const GRAIN: usize = 128;

struct Flake {
    x: f32,
    y: f32,
    r: f32,
    speed: f32,
    phase: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Held,
    Flying,
    /// leży na zaspie
    Ground,
    /// stoi na kuli o tym numerze
    On(u32),
}

struct Ball {
    id: u32,
    at: Pos2,
    r: f32,
    vel: Vec2,
    state: State,
    /// obrót od toczenia
    turn: f32,
}

impl Ball {
    fn new(id: u32, at: Pos2, r: f32, state: State) -> Self {
        Self { id, at, r, vel: Vec2::ZERO, state, turn: 0.0 }
    }
}

/// Promień kuli po doklejeniu `area` odgarniętego śniegu.
fn grown(r: f32, area: f32) -> f32 {
    (r * r + area * PACK / std::f32::consts::PI).sqrt().min(MAX_R.max(r))
}

/// Nierówny obrys bryłki śniegu (zawsze wypukły).
fn blob(center: Pos2, r: f32, seed: f32, turn: f32, points: usize) -> Vec<Pos2> {
    (0..points)
        .map(|i| {
            let a = i as f32 / points as f32 * std::f32::consts::TAU;
            let k = 1.0 + 0.035 * (3.0 * a + seed).sin() + 0.02 * (5.0 * a + seed * 1.7).sin();
            center + Vec2::angled(a + turn) * r * k
        })
        .collect()
}

/// Okruch po rozbitej śnieżce.
struct Bit {
    at: Pos2,
    vel: Vec2,
    r: f32,
    life: f32,
}

#[derive(Default)]
pub struct Snow {
    flakes: Vec<Flake>,
    pile: Vec<f32>,
    balls: Vec<Ball>,
    bits: Vec<Bit>,
    next_id: u32,
    seed: u32,
    time: f32,
    size: Vec2,
    /// gdzie wzięto kulę (w oknie): puszczenie przycisku daleko stąd to przeciągnięcie
    taken: Pos2,
    /// ostatnie położenie kursora w ramce
    last: Option<Pos2>,
    /// śnieg odgarnięty, z którego jeszcze nie ma kulki
    swept: f32,
    grain: Option<egui::TextureHandle>,
}

/// Dół ramki w punkcie `x`: w rogach idzie po zaokrągleniu.
fn floor_at(size: Vec2, x: f32) -> f32 {
    let r = f32::from(radius::XXL);
    let d = x.min(size.x - x).clamp(0.0, r);
    size.y - r + (r * r - (r - d) * (r - d)).sqrt()
}

/// Ile śniegu mieści kolumna: wierzch zaspy jest prawie równy, z długimi łagodnymi falami,
/// a w zaokrąglonych rogach dochodzi do ramki.
fn limit(size: Vec2, i: usize) -> f32 {
    let x = (i as f32 * COL).min(size.x);
    let top = DEEP + 3.0 * (x * 0.013).sin() + 1.6 * (x * 0.041 + 1.3).sin() + 0.6 * (x * 0.13).sin();
    (top - (size.y - floor_at(size, x))).max(0.0)
}

impl Snow {
    /// Losowa liczba 0–1 (xorshift; do śniegu w zupełności wystarcza).
    fn rand(&mut self) -> f32 {
        let mut x = self.seed.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn col(&self, x: f32) -> usize {
        ((x / COL).max(0.0) as usize).min(self.pile.len().saturating_sub(1))
    }

    fn depth(&self, x: f32) -> f32 {
        self.pile.get(self.col(x)).copied().unwrap_or(0.0)
    }

    /// Wysokość (y) powierzchni zaspy.
    fn surface(&self, x: f32) -> f32 {
        floor_at(self.size, x) - self.depth(x)
    }

    /// Dokłada śnieg wokół `x` (`amount` to suma wysokości kolumn).
    fn add(&mut self, x: f32, amount: f32, spread: usize) {
        if self.pile.is_empty() {
            return;
        }
        let mid = self.col(x) as isize;
        let spread = spread as isize;
        let total = ((spread + 1) * (spread + 1)) as f32;
        for o in -spread..=spread {
            let i = mid + o;
            if i < 0 || i as usize >= self.pile.len() {
                continue;
            }
            let share = (spread + 1 - o.abs()) as f32 / total;
            let i = i as usize;
            self.pile[i] = (self.pile[i] + amount * share).min(limit(self.size, i).max(self.pile[i]));
        }
    }

    /// Zbiera śnieg spod kuli; zwraca, ile go ubyło.
    fn scoop(&mut self, x: f32, half: f32, amount: f32) -> f32 {
        if self.pile.is_empty() {
            return 0.0;
        }
        let (a, b) = (self.col(x - half), self.col(x + half));
        let mut got = 0.0;
        for h in &mut self.pile[a..=b] {
            let take = amount.min(*h);
            *h -= take;
            got += take;
        }
        got
    }

    fn resize(&mut self, size: Vec2) {
        if self.size == size {
            return;
        }
        self.size = size;
        // na start leży już trochę śniegu, żeby od razu było z czego lepić
        let fresh = self.pile.is_empty();
        self.pile.resize((size.x / COL).ceil().max(1.0) as usize, 0.0);
        if fresh {
            for (i, h) in self.pile.iter_mut().enumerate() {
                *h = limit(size, i) * 0.6;
            }
        }
        for (i, h) in self.pile.iter_mut().enumerate() {
            *h = h.min(limit(size, i));
        }
        for b in &mut self.balls {
            b.at.x = b.at.x.clamp(b.r, (size.x - b.r).max(b.r));
        }
        // rzadki śnieg, tak samo gęsty w małym i dużym oknie
        let count = ((size.x * size.y / 11000.0) as usize).clamp(20, 150);
        self.flakes.truncate(count);
        while self.flakes.len() < count {
            let f = self.flake(true);
            self.flakes.push(f);
        }
    }

    fn flake(&mut self, anywhere: bool) -> Flake {
        let r = 1.6 + self.rand() * self.rand() * 1.7;
        Flake {
            x: self.rand() * self.size.x,
            y: if anywhere { self.rand() * self.size.y } else { -4.0 },
            r,
            speed: 14.0 + r * 8.0 + self.rand() * 10.0,
            phase: self.rand() * 6.28,
        }
    }

    fn fall(&mut self, dt: f32) {
        for i in 0..self.flakes.len() {
            let f = &mut self.flakes[i];
            f.y += f.speed * dt;
            f.x += (self.time * 0.9 + f.phase).sin() * 9.0 * dt;
            let (x, y, r) = (f.x.rem_euclid(self.size.x.max(1.0)), f.y, f.r);
            f.x = x;
            if y >= self.surface(x) {
                self.add(x, 3.3 * r, 3);
                self.flakes[i] = self.flake(false);
            }
        }
        for (i, h) in self.pile.iter_mut().enumerate() {
            let max = limit(self.size, i);
            if *h < max {
                *h = (*h + REFILL * (1.0 + 0.5 * (i as f32 * 0.3).sin()) * dt).min(max);
            } else {
                // nadmiar (na przykład z rozbitej kuli) powoli siada
                *h += (max - *h) * (dt * 0.5).min(1.0);
            }
        }
        // zbyt strome ściany zsypują się na sąsiadów
        for i in 1..self.pile.len() {
            // liczy się wysokość wierzchu, nie grubość: z zaokrąglonych rogów śnieg zjeżdża na dół
            let floor = |i: usize| floor_at(self.size, i as f32 * COL);
            let d = (floor(i - 1) - self.pile[i - 1]) - (floor(i) - self.pile[i]);
            if d.abs() > 3.0 {
                let (from, to) = if d > 0.0 { (i, i - 1) } else { (i - 1, i) };
                let m = ((d.abs() - 3.0) * 0.25).min(self.pile[from]);
                self.pile[from] -= m;
                self.pile[to] += m;
            }
        }
    }

    fn ball(&self, id: u32) -> Option<&Ball> {
        self.balls.iter().find(|b| b.id == id)
    }

    /// Kula najbliżej punktu, jeśli da się do niej sięgnąć.
    fn ball_at(&self, p: Pos2) -> Option<usize> {
        let gap = |b: &Ball| b.at.distance(p) - b.r;
        (0..self.balls.len())
            .filter(|&i| gap(&self.balls[i]) <= REACH)
            .min_by(|&a, &c| gap(&self.balls[a]).total_cmp(&gap(&self.balls[c])))
    }

    fn occupied(&self, id: u32) -> bool {
        self.balls.iter().any(|b| b.state == State::On(id))
    }

    /// Wolna kula, na której `i` może stanąć (jest nad nią i dość blisko środka).
    fn support(&self, i: usize, reach: f32) -> Option<u32> {
        let b = &self.balls[i];
        self.balls
            .iter()
            .filter(|o| o.id != b.id && matches!(o.state, State::Ground | State::On(_)) && !self.occupied(o.id))
            .filter(|o| {
                let above = o.at.y - b.at.y;
                (b.at.x - o.at.x).abs() < o.r * 0.9 && above > o.r * 0.3 && above < o.r + b.r + reach
            })
            .min_by(|a, c| a.at.distance(b.at).total_cmp(&c.at.distance(b.at)))
            .map(|o| o.id)
    }

    /// Kursor przejechał z `from` do `to`: odgarnia śnieg i pcha przed sobą kulę, a gdy żadnej nie ma, lepi nową.
    fn sweep(&mut self, from: Pos2, to: Pos2, dt: f32) {
        let dx = to.x - from.x;
        if self.pile.is_empty() || dx.abs() < 0.5 || dx.abs() > 250.0 {
            return;
        }
        let dir = dx.signum();
        let end = self.pile.len() - 1;
        let steps = (dx.abs() / COL).ceil() as usize;
        for s in 0..=steps {
            let p = from.lerp(to, s as f32 / steps as f32);
            if p.y < self.surface(p.x) - 3.0 {
                continue;
            }
            let i = self.col(p.x);
            for h in &mut self.pile[i.saturating_sub(1)..=(i + 1).min(end)] {
                self.swept += (*h - CRUST).max(0.0) * COL;
                *h = h.min(CRUST);
            }
        }
        // bałwana kursor nie rusza, a kulę pcha z boku, nie od góry (z góry można ją spokojnie złapać)
        let lead = |b: &Ball| (b.at.x - to.x) * dir;
        let ahead = (0..self.balls.len())
            .filter(|&i| {
                let b = &self.balls[i];
                b.state == State::Ground
                    && !self.occupied(b.id)
                    && lead(b) > -(b.r * 0.5 + dx.abs())
                    && lead(b) < b.r + 10.0
                    && to.y > b.at.y - b.r * 0.3
            })
            .min_by(|&a, &c| lead(&self.balls[a]).total_cmp(&lead(&self.balls[c])));
        let speed = (dx / dt.max(0.004)).clamp(-PUSH, PUSH);
        let width = self.size.x;
        if let Some(i) = ahead {
            let feed = std::mem::take(&mut self.swept);
            let b = &mut self.balls[i];
            b.r = grown(b.r, feed);
            if speed.abs() > 40.0 {
                let edge = to.x + dir * b.r * 0.8;
                if (b.at.x - edge) * dir < 0.0 {
                    b.turn += (edge - b.at.x) / b.r;
                    b.at.x = edge;
                }
                if b.vel.x * dir < speed.abs() {
                    b.vel.x = speed;
                }
            }
            b.at.x = b.at.x.clamp(b.r, (width - b.r).max(b.r));
        } else if self.swept > SEED {
            let r = grown(0.0, std::mem::take(&mut self.swept));
            self.make_room();
            self.next_id += 1;
            let x = (to.x + dir * (r + 4.0)).clamp(r, (width - r).max(r));
            let at = Pos2::new(x, self.rest(x, r));
            let mut b = Ball::new(self.next_id, at, r, State::Ground);
            b.vel.x = speed;
            self.balls.push(b);
        } else if to.y < floor_at(self.size, to.x) - DEEP - 10.0 {
            self.swept = 0.0;
        }
    }

    /// Wysokość (y) środka kuli leżącej na zaspie; lekko się w nią zapada.
    fn rest(&self, x: f32, r: f32) -> f32 {
        let depth = (self.depth(x - r * 0.5) + self.depth(x) + self.depth(x + r * 0.5)) / 3.0;
        floor_at(self.size, x) - depth * 0.85 - r * 0.93
    }

    /// Gdy kul jest za dużo, najstarsza luźna topnieje.
    fn make_room(&mut self) {
        if self.balls.len() >= MAX_BALLS {
            let old = self.balls.iter().position(|b| b.state == State::Ground && !self.occupied(b.id));
            self.balls.remove(old.unwrap_or(0));
        }
    }

    /// Kula tocząca się po zaspie: zwalnia, zbiera śnieg, odbija się od ścian i trąca inne kule.
    fn roll(&mut self, i: usize, dt: f32) {
        let (id, x, r, v) = (self.balls[i].id, self.balls[i].at.x, self.balls[i].r, self.balls[i].vel.x);
        if v.abs() < 4.0 {
            self.balls[i].vel = Vec2::ZERO;
            return;
        }
        let (low, high) = (r, (self.size.x - r).max(r));
        let mut to = x + v * dt;
        let mut speed = v * (-4.0 * dt).exp();
        if to < low || to > high {
            to = to.clamp(low, high);
            speed = -v * 0.35;
        }
        let hit = self.balls.iter().position(|o| {
            o.id != id && o.state == State::Ground && (o.at.x - to).abs() < (o.r + r) * 0.92 && (o.at.x - x) * v > 0.0
        });
        if let Some(k) = hit {
            to = (self.balls[k].at.x - v.signum() * (self.balls[k].r + r) * 0.92).clamp(low, high);
            if self.occupied(self.balls[k].id) || self.occupied(id) {
                speed = -v * 0.3;
            } else {
                self.balls[k].vel.x = v * 0.7;
                speed = v * 0.2;
            }
        }
        let got = if self.depth(to) > CRUST { self.scoop(to, r * 0.4, (to - x).abs() * 0.06) } else { 0.0 };
        let b = &mut self.balls[i];
        b.turn += (to - x) / r;
        b.at.x = to;
        b.vel = Vec2::new(speed, 0.0);
        b.r = grown(r, got * COL);
    }

    /// Początek chwytu: istniejąca kula albo nowa, ulepiona z zaspy.
    fn grab(&mut self, p: Pos2) {
        let i = match self.ball_at(p) {
            Some(i) => i,
            None => {
                self.make_room();
                self.scoop(p.x, START_R, 6.0);
                self.next_id += 1;
                self.balls.push(Ball::new(self.next_id, p, START_R, State::Held));
                self.balls.len() - 1
            }
        };
        let mut b = self.balls.remove(i);
        b.state = State::Held;
        b.vel = Vec2::ZERO;
        self.balls.push(b);
    }

    /// Trzymana kula idzie za kursorem; tocząc się po zaspie, rośnie.
    fn carry(&mut self, p: Pos2, dt: f32) {
        let Some(i) = self.balls.iter().position(|b| b.state == State::Held) else { return };
        let size = self.size;
        let b = &self.balls[i];
        let (old, r) = (b.at, b.r);
        let x = p.x.clamp(r, (size.x - r).max(r));
        let ground = self.surface(x);
        let rolling = p.y + r >= ground - 6.0 && self.depth(x) > 1.0;
        // po zaspie kula się toczy, nie wpada pod nią
        let at = Pos2::new(x, p.y.min(floor_at(size, x) - r).max(r));
        let mut bigger = r;
        let moved = (at.x - old.x).abs();
        if rolling && moved > 0.0 && r < MAX_R {
            // około 20 px w bok to prawie milimetr kuli więcej, niezależnie od jej wielkości
            self.scoop(x, r * 0.6, moved * 0.08);
            bigger = (r + moved * 0.035).min(MAX_R);
        }
        let b = &mut self.balls[i];
        let speed = (at - old) / dt.max(0.001);
        b.vel += (speed - b.vel) * (1.0 - (-dt * 14.0).exp());
        b.at = at;
        b.r = bigger;
        if rolling {
            b.turn += (at.x - old.x) / bigger;
        }
    }

    fn release(&mut self) {
        let Some(i) = self.balls.iter().position(|b| b.state == State::Held) else { return };
        let slow = self.balls[i].vel.length() < 260.0;
        match self.support(i, 16.0).filter(|_| slow) {
            Some(under) => {
                self.stack(i, under);
            }
            None => {
                let b = &mut self.balls[i];
                b.state = State::Flying;
                b.vel = b.vel.clamp(Vec2::splat(-900.0), Vec2::splat(900.0));
            }
        }
    }

    /// Stawia kulę `i` na kuli `under`. Bałwan ma najwyżej dwie kule, a górna nie może być większa
    /// od dolnej: inaczej wszystko się rozsypuje (wtedy zwraca `true`).
    fn stack(&mut self, i: usize, under: u32) -> bool {
        let Some(o) = self.ball(under) else { return false };
        let mut broken = Vec::new();
        if let State::On(base) = o.state {
            broken = vec![self.balls[i].id, under, base];
        } else if self.balls[i].r > o.r + 0.5 {
            broken = vec![self.balls[i].id, under];
        }
        if !broken.is_empty() {
            for id in broken {
                if let Some(k) = self.balls.iter().position(|b| b.id == id) {
                    self.splat(k);
                }
            }
            return true;
        }
        let at = Pos2::new(o.at.x, o.at.y - (o.r + self.balls[i].r) * 0.8);
        let b = &mut self.balls[i];
        b.at = at;
        b.vel = Vec2::ZERO;
        b.state = State::On(under);
        if let Some(o) = self.balls.iter_mut().find(|o| o.id == under) {
            o.vel = Vec2::ZERO;
        }
        false
    }

    fn splat(&mut self, i: usize) {
        let b = self.balls.remove(i);
        self.add(b.at.x, b.r * b.r * 0.6, 6);
        // im większa kula, tym więcej odłamków
        for _ in 0..(b.r * 1.6) as usize {
            let from = Vec2::new(self.rand() - 0.5, self.rand() - 0.5) * b.r * 1.6;
            let vel = from * 9.0 + Vec2::new(0.0, -self.rand() * 160.0);
            let r = 1.5 + self.rand() * b.r * 0.14;
            self.bits.push(Bit { at: b.at + from, vel, r, life: 0.7 });
        }
    }

    fn physics(&mut self, dt: f32) {
        let mut i = 0;
        while i < self.balls.len() {
            let (id, state) = (self.balls[i].id, self.balls[i].state);
            match state {
                State::Held => {}
                State::Ground => {
                    self.roll(i, dt);
                    let b = &self.balls[i];
                    let y = self.rest(b.at.x, b.r);
                    if b.vel.x == 0.0 && b.at.y - b.r > self.surface(b.at.x) + 2.0 && !self.occupied(id) {
                        // całkiem przysypana: znika w zaspie
                        self.balls.remove(i);
                        continue;
                    }
                    let b = &mut self.balls[i];
                    // tocząc się, wjeżdża na śnieg; leżąc, wrasta w rosnącą zaspę
                    if b.vel.x != 0.0 || y > b.at.y {
                        b.at.y += (y - b.at.y) * (dt * 14.0).min(1.0);
                    }
                }
                State::On(under) => match self.ball(under).filter(|o| o.state != State::Held && o.state != State::Flying) {
                    Some(o) => {
                        let y = o.at.y - (o.r + self.balls[i].r) * 0.8;
                        let x = o.at.x;
                        self.balls[i].at = Pos2::new(x, y);
                    }
                    None => {
                        self.balls[i].state = State::Flying;
                        self.balls[i].vel = Vec2::ZERO;
                    }
                },
                State::Flying => {
                    let size = self.size;
                    let b = &mut self.balls[i];
                    b.vel.y += GRAVITY * dt;
                    b.at += b.vel * dt;
                    let side = b.at.x < b.r || b.at.x > size.x - b.r;
                    if side && b.vel.x.abs() > BREAK {
                        self.splat(i);
                        continue;
                    }
                    if side {
                        b.at.x = b.at.x.clamp(b.r, (size.x - b.r).max(b.r));
                        b.vel.x *= -0.4;
                    }
                    if b.at.y < b.r {
                        b.at.y = b.r;
                        b.vel.y = 0.0;
                    }
                    let (at, r, speed, vel) = (b.at, b.r, b.vel.length(), b.vel);
                    // mocne trafienie rozwala stojące kule
                    let hit = self.balls.iter().position(|o| o.id != id && matches!(o.state, State::Ground | State::On(_)) && o.at.distance(at) < (o.r + r) * 0.85);
                    if let Some(h) = hit
                        && speed > BREAK
                    {
                        self.balls[h].state = State::Flying;
                        self.balls[h].vel = vel * 0.55 + Vec2::new(0.0, -120.0);
                        self.splat(i);
                        continue;
                    } else if vel.y > 0.0
                        && speed <= BREAK
                        && let Some(under) = self.support(i, 0.0)
                        && self.ball(under).is_some_and(|o| o.at.distance(at) <= (o.r + r) * 0.95)
                    {
                        if self.stack(i, under) {
                            continue;
                        }
                    } else if at.y + r * 0.8 >= self.surface(at.x) {
                        if speed > BREAK {
                            self.splat(i);
                            continue;
                        }
                        let b = &mut self.balls[i];
                        b.state = State::Ground;
                        b.vel = Vec2::new(vel.x * 0.6, 0.0);
                    }
                }
            }
            i += 1;
        }
        for b in &mut self.bits {
            b.vel.y += GRAVITY * 0.6 * dt;
            b.at += b.vel * dt;
            b.life -= dt;
        }
        self.bits.retain(|b| b.life > 0.0);
    }

    fn busy(&self) -> bool {
        !self.bits.is_empty() || self.balls.iter().any(|b| matches!(b.state, State::Held | State::Flying) || b.vel.x != 0.0)
    }

    /// Kafelek z drobnym ziarnem: dzięki niemu śnieg nie wygląda jak gładka plama.
    fn grain(&mut self, ctx: &egui::Context) -> egui::TextureId {
        if self.grain.is_none() {
            let pixels = (0..GRAIN * GRAIN)
                .map(|_| {
                    let n = self.rand();
                    Color32::from_gray(if n > 0.86 { 234 + (self.rand() * 10.0) as u8 } else { 246 + (n * 10.0) as u8 })
                })
                .collect();
            let image = egui::ColorImage::new([GRAIN, GRAIN], pixels);
            let options = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
            self.grain = Some(ctx.load_texture("snow-grain", image, options));
        }
        self.grain.as_ref().map(|g| g.id()).unwrap_or_default()
    }

    fn paint(&self, painter: &egui::Painter, grain: egui::TextureId, origin: Vec2, dark: bool, look: Option<Pos2>) {
        // ciepła, złamana biel; na jasnym motywie ciemniejsza, żeby śnieg było widać
        let white = if dark { Color32::from_rgb(236, 235, 231) } else { Color32::from_rgb(216, 219, 224) };
        let shade = if dark { Color32::from_rgb(196, 195, 190) } else { Color32::from_rgb(176, 181, 190) };
        let uv = |p: Vec2| (p / GRAIN as f32).to_pos2();
        let at = |p: Pos2| p + origin;
        for f in &self.flakes {
            // płatki poza zaokrągleniem rogów się nie rysują
            if f.y < floor_at(self.size, f.x) {
                // drobinka: krzywy, powoli obracający się okruch
                let a = Vec2::angled(f.phase + self.time * 0.7) * f.r;
                let b = a.rot90() * 0.55;
                let p = at(Pos2::new(f.x, f.y));
                let c = white.gamma_multiply((0.35 + f.r * 0.17).min(0.9));
                painter.add(Shape::convex_polygon(vec![p + a, p + b, p - a * 0.8, p - b * 0.8], c, Stroke::NONE));
            }
        }
        // kule od dołu stosu, żeby wyższe zasłaniały niższe
        let mut order: Vec<&Ball> = self.balls.iter().collect();
        order.sort_by(|a, b| (a.state == State::Held).cmp(&(b.state == State::Held)).then(b.at.y.total_cmp(&a.at.y)));
        let draw = |b: &Ball| {
            let outline = blob(at(b.at), b.r, b.id as f32 * 2.4, b.turn, 36);
            // ziarno obraca się razem z kulą
            let mut mesh = egui::Mesh::with_texture(grain);
            let mut vertex = |p: Pos2, r: f32, a: f32| {
                mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: uv(Vec2::angled(a) * r + Vec2::splat(b.id as f32 * 37.0)), color: white });
            };
            vertex(at(b.at), 0.0, 0.0);
            for (i, p) in outline.iter().enumerate() {
                vertex(*p, b.r, i as f32 / outline.len() as f32 * std::f32::consts::TAU);
            }
            let n = outline.len() as u32;
            for i in 0..n {
                mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
            }
            painter.add(Shape::mesh(mesh));
            // cienki obrys oddziela kulę od zaspy i od drugiej kuli
            painter.add(Shape::closed_line(outline, Stroke::new(1.0, shade.gamma_multiply(0.55))));
        };
        // leżące kule siedzą w śniegu, więc zaspa zasłania ich spód
        order.iter().filter(|b| b.state == State::Ground).for_each(|b| draw(b));
        // zaspa: pas trójkątów od dołu ramki do powierzchni
        let mut mesh = egui::Mesh::with_texture(grain);
        let mut top = Vec::with_capacity(self.pile.len() + 2);
        let mut x = 0.0;
        loop {
            let low = floor_at(self.size, x);
            // wygładzony wierzch, bez schodków między kolumnami
            let right = (x + COL).min(self.size.x);
            let high = ((self.surface((x - COL).max(0.0)) + self.surface(x) * 2.0 + self.surface(right)) / 4.0).min(low);
            let n = mesh.vertices.len() as u32;
            for y in [high, low] {
                mesh.vertices.push(egui::epaint::Vertex { pos: at(Pos2::new(x, y)), uv: uv(Vec2::new(x, y)), color: white });
            }
            if n > 0 {
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
            top.push((Pos2::new(x, high), low - high));
            if x >= self.size.x {
                break;
            }
            x = (x + COL).min(self.size.x);
        }
        painter.add(Shape::mesh(mesh));
        for w in top.windows(2) {
            if w[0].1 > 0.5 || w[1].1 > 0.5 {
                painter.line_segment([at(w[0].0), at(w[1].0)], Stroke::new(1.5, white));
            }
        }
        order.iter().filter(|b| b.state != State::Ground).for_each(|b| draw(b));
        // twarz i ręce na wierzchu, gdy kule stoją jedna na drugiej
        for b in &order {
            let State::On(under) = b.state else { continue };
            if self.occupied(b.id) {
                continue;
            }
            let coal = Color32::from_rgb(40, 38, 38);
            // twarz obraca się w stronę myszy: im dalej kursor, tym mocniej (do 100 px)
            let gaze = look.map_or(Vec2::ZERO, |m| {
                let d = m - b.at;
                d / d.length().max(100.0)
            });
            let c = at(b.at) + Vec2::new(gaze.x * 0.24, gaze.y * 0.16 - 0.04) * b.r;
            let eye = (b.r * 0.085).max(1.0);
            // oczy zbliżają się do siebie, gdy głowa patrzy w bok
            let apart = b.r * (0.32 - 0.06 * gaze.x.abs());
            for side in [-1.0f32, 1.0] {
                painter.circle_filled(c + Vec2::new(side * apart, -b.r * 0.18), eye, coal);
            }
            // marchewka: z przodu krótka, z boku długa
            let base = c + Vec2::new(0.0, b.r * 0.1);
            let aim = Vec2::new(gaze.x, gaze.y * 0.6 + 0.12);
            let tip = base + aim.normalized() * b.r * (0.16 + 0.42 * gaze.x.abs());
            let wide = aim.normalized().rot90() * b.r * 0.1;
            painter.circle_filled(base, b.r * 0.1, Color32::from_rgb(226, 112, 62));
            painter.add(Shape::convex_polygon(vec![base - wide, tip, base + wide], Color32::from_rgb(226, 112, 62), Stroke::NONE));
            let Some(body) = self.ball(under) else { continue };
            // krótkie ciemne gałązki z rozwidleniem
            let twig = if dark { Color32::from_rgb(92, 80, 72) } else { Color32::from_rgb(84, 66, 54) };
            for side in [-1.0f32, 1.0] {
                let p = |x: f32, y: f32| at(body.at) + Vec2::new(side * x, y) * body.r;
                painter.line_segment([p(0.86, -0.2), p(1.18, -0.42)], Stroke::new((body.r * 0.09).max(1.4), twig));
                for end in [p(1.2, -0.72), p(1.42, -0.52)] {
                    painter.line_segment([p(1.18, -0.42), end], Stroke::new((body.r * 0.06).max(1.0), twig));
                }
            }
        }
        for b in &self.bits {
            let c = white.gamma_multiply((b.life / 0.7).clamp(0.0, 1.0));
            painter.add(Shape::convex_polygon(blob(at(b.at), b.r, b.vel.x, b.life * 6.0, 8), c, Stroke::NONE));
        }
    }
}

/// Klatka zimy w ramce `pane`; wołać po narysowaniu strony, żeby mysz nad śniegiem trafiała tutaj.
/// `blocked`: nad ramką leży okno dialogowe, więc nie łapiemy myszy.
pub fn show(snow: &mut Snow, ui: &mut egui::Ui, pane: Rect, dark: bool, blocked: bool) {
    let ctx = ui.ctx().clone();
    if pane.width() < 80.0 || pane.height() < 80.0 || ctx.input(|i| i.viewport().minimized == Some(true)) {
        return;
    }
    snow.resize(pane.size());
    let (dt, pointer, pressed, released) =
        ctx.input(|i| (i.stable_dt.min(0.05), i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_released()));
    snow.time += dt;
    let origin = pane.min.to_vec2();
    let local = pointer.map(|p| p - origin);
    let held = snow.balls.iter().any(|b| b.state == State::Held);

    // mysz łapiemy tylko nad śniegiem i kulami (i nie spod menu), reszta strony działa jak zwykle
    let inside = !blocked && pointer.is_some_and(|p| pane.contains(p) && ctx.layer_id_at(p).is_none_or(|layer| layer == ui.layer_id()));
    let over = inside
        && local.is_some_and(|l| {
            snow.ball_at(l).is_some() || (snow.depth(l.x) > 1.0 && l.y >= snow.surface(l.x) - 4.0)
        });
    let hand = pointer.filter(|_| over || held);
    if let Some(p) = hand {
        // zasłaniamy to, co pod kursorem: kliknięcie w śnieg nie może otworzyć karty pod spodem
        ui.interact(Rect::from_center_size(p, Vec2::splat(40.0)), Id::unique("snow-grab"), Sense::click_and_drag());
        crate::handcursor::show(held);
    }
    // samo przesuwanie kursora odgarnia śnieg i toczy kulki
    let from = std::mem::replace(&mut snow.last, local.filter(|_| inside));
    if !held
        && !pressed
        && inside
        && let (Some(from), Some(to)) = (from, local)
    {
        snow.sweep(from, to, dt);
    }
    if pressed
        && !held
        && over
        && let (Some(p), Some(l)) = (pointer, local)
    {
        snow.grab(l);
        snow.taken = p;
    }
    // bez trzymania przycisku: klik bierze, kula idzie za kursorem, drugi klik odkłada
    // (przeciągnięcie i puszczenie też działa)
    if let Some(l) = local {
        snow.carry(l, dt);
    }
    let dragged = released && pointer.is_some_and(|p| p.distance(snow.taken) > 30.0);
    if (held && (pressed || dragged)) || pointer.is_none() || blocked {
        snow.release();
    }
    snow.fall(dt);
    snow.physics(dt);

    let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("snow"))).with_clip_rect(pane);
    let grain = snow.grain(&ctx);
    snow.paint(&painter, grain, origin, dark, pointer.map(|p| p - origin));
    if hand.is_some() {
        crate::handcursor::show(snow.balls.iter().any(|b| b.state == State::Held));
    }
    if snow.busy() {
        ctx.request_repaint();
    } else {
        // samemu padaniu wystarcza 30 klatek na sekundę
        ctx.request_repaint_after(std::time::Duration::from_millis(31));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snow() -> Snow {
        let mut s = Snow::default();
        s.resize(Vec2::new(400.0, 300.0));
        s
    }

    fn run(s: &mut Snow, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            s.physics(1.0 / 60.0);
        }
    }

    #[test]
    fn pile_follows_rounded_corners_and_stays_bounded() {
        let mut s = snow();
        assert!(floor_at(s.size, 0.0) < floor_at(s.size, 200.0));
        assert_eq!(floor_at(s.size, 200.0), 300.0);
        for _ in 0..2000 {
            s.add(200.0, 20.0, 3);
        }
        assert!((0..s.pile.len()).all(|i| s.pile[i] <= limit(s.size, i)));
        assert!(s.depth(200.0) > 14.0);
    }

    #[test]
    fn rolling_grows_a_ball() {
        let mut s = snow();
        s.pile.iter_mut().for_each(|h| *h = 25.0);
        s.grab(Pos2::new(40.0, 280.0));
        for x in 0..150 {
            s.carry(Pos2::new(40.0 + x as f32 * 2.0, 285.0), 1.0 / 60.0);
        }
        assert!(s.balls[0].r > START_R + 6.0, "{}", s.balls[0].r);
    }

    #[test]
    fn hard_throw_breaks_even_a_big_ball() {
        let mut s = snow();
        s.balls.push(Ball { id: 1, at: Pos2::new(200.0, 100.0), r: MAX_R, vel: Vec2::new(0.0, 500.0), state: State::Flying, turn: 0.0 });
        run(&mut s, 1.0);
        assert!(s.balls.is_empty());
    }

    fn put(s: &mut Snow, id: u32, x: f32, y: f32, r: f32) {
        s.balls.push(Ball::new(id, Pos2::new(x, y), r, State::Held));
        s.release();
    }

    #[test]
    fn third_ball_breaks_the_snowman() {
        let mut s = snow();
        s.balls.push(Ball::new(1, Pos2::new(200.0, 280.0), 20.0, State::Ground));
        put(&mut s, 2, 200.0, 250.0, 14.0);
        assert_eq!(s.balls.len(), 2);
        let top = s.balls[1].at;
        put(&mut s, 3, top.x, top.y - 18.0, 9.0);
        assert!(s.balls.is_empty());
    }

    #[test]
    fn bigger_ball_on_top_breaks_both() {
        let mut s = snow();
        s.balls.push(Ball::new(1, Pos2::new(200.0, 280.0), 12.0, State::Ground));
        put(&mut s, 2, 200.0, 255.0, 20.0);
        assert!(s.balls.is_empty());
    }

    #[test]
    fn ball_put_on_ball_stays_and_falls_without_it() {
        let mut s = snow();
        s.balls.push(Ball::new(1, Pos2::new(200.0, 280.0), 20.0, State::Ground));
        s.balls.push(Ball::new(2, Pos2::new(203.0, 250.0), 12.0, State::Held));
        s.next_id = 2;
        s.release();
        assert_eq!(s.balls[1].state, State::On(1));
        s.balls.remove(0);
        run(&mut s, 2.0);
        assert_eq!(s.balls[0].state, State::Ground);
    }

    /// Przesuwa kursor po śniegu tak, jak robi to mysz: bez żadnego kliknięcia.
    fn drag_over(s: &mut Snow, from: f32, to: f32) {
        let steps = ((to - from).abs() / 5.0) as usize;
        for k in 0..steps {
            let x = |k: usize| from + (to - from) * k as f32 / steps as f32;
            s.sweep(Pos2::new(x(k), 292.0), Pos2::new(x(k + 1), 292.0), 1.0 / 60.0);
            s.physics(1.0 / 60.0);
        }
    }

    #[test]
    fn sweeping_clears_snow_and_rolls_a_growing_ball() {
        let mut s = snow();
        for (i, h) in s.pile.iter_mut().enumerate() {
            *h = limit(Vec2::new(400.0, 300.0), i);
        }
        drag_over(&mut s, 60.0, 130.0);
        assert_eq!(s.balls.len(), 1);
        let small = s.balls[0].r;
        drag_over(&mut s, 130.0, 300.0);
        assert_eq!(s.balls.len(), 1);
        assert!(s.balls[0].r > small + 3.0, "{small} -> {}", s.balls[0].r);
        assert!(s.balls[0].at.x > 300.0);
        assert!(s.depth(200.0) <= CRUST);
        assert!(s.depth(30.0) > CRUST);
    }

    #[test]
    fn pushed_ball_rolls_on_stops_and_stays_in_the_pane() {
        let mut s = snow();
        s.balls.push(Ball::new(1, Pos2::new(200.0, 280.0), 12.0, State::Ground));
        s.balls[0].vel.x = PUSH;
        run(&mut s, 8.0);
        assert_eq!(s.balls.len(), 1);
        assert_eq!(s.balls[0].vel, Vec2::ZERO);
        assert!((s.balls[0].r..=400.0 - s.balls[0].r).contains(&s.balls[0].at.x));
    }

    #[test]
    fn sweeping_leaves_a_snowman_alone() {
        let mut s = snow();
        s.balls.push(Ball::new(1, Pos2::new(200.0, 280.0), 20.0, State::Ground));
        put(&mut s, 2, 200.0, 250.0, 14.0);
        drag_over(&mut s, 60.0, 340.0);
        assert!(s.balls.iter().any(|b| b.id == 2 && b.state == State::On(1)));
        assert_eq!(s.balls.iter().find(|b| b.id == 1).map(|b| b.at.x), Some(200.0));
    }

    #[test]
    fn pushed_ball_stays_within_reach_of_the_cursor() {
        let mut s = snow();
        drag_over(&mut s, 60.0, 200.0);
        // szybkie machnięcie i chwila zwłoki przed kliknięciem
        for k in 0..4 {
            let x = 200.0 + 25.0 * k as f32;
            s.sweep(Pos2::new(x, 292.0), Pos2::new(x + 25.0, 292.0), 1.0 / 60.0);
            s.physics(1.0 / 60.0);
        }
        run(&mut s, 0.1);
        assert_eq!(s.balls.len(), 1);
        assert!(s.ball_at(Pos2::new(300.0, 292.0)).is_some(), "{:?}", s.balls[0].at);
        let stop = s.balls[0].at.x;
        run(&mut s, 2.0);
        assert!(s.balls[0].at.x - stop < 25.0);
    }
}