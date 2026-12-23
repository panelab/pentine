//! Spaced repetition: FSRS-6, with a one minute step after a card is missed. It keeps how long a
//! memory lasts and how hard the card is, and brings a card back when the chance I still know it has
//! fallen to what I asked for. The formulas and the usual numbers in them are those of fsrs-rs.

use serde::{Deserialize, Serialize};

const MIN: i64 = 60_000;
const DAY: f32 = 86_400_000.0;
/// Reviews closer than this, in days, are one sitting.
const SITTING: f32 = 0.5;
const LONGEST: f32 = 36_500.0;

fn is_zero(v: &f32) -> bool { *v == 0.0 }
fn is_never(v: &i64) -> bool { *v == 0 }

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Sched {
    /// When the card is next due, in Unix milliseconds. 0 is a card never seen, due at once.
    pub due: i64,
    /// Days between the last review and `due`.
    pub interval: f32,
    /// How easy SM-2 took it to be. Kept for cards from before FSRS, and for Anki.
    pub ease: f32,
    pub reps: u32,
    pub lapses: u32,
    /// Days until there's a 90% chance of knowing it, and how hard it is from 1 to 10. 0 until it's
    /// been reviewed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stable: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hard: f32,
    /// When it was last reviewed.
    #[serde(default, skip_serializing_if = "is_never")]
    pub last: i64,
}

impl Default for Sched {
    fn default() -> Self { Sched { due: 0, interval: 0.0, ease: 2.5, reps: 0, lapses: 0, stable: 0.0, hard: 0.0, last: 0 } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grade { Again, Hard, Good, Easy }

impl Grade {
    pub const ALL: [Grade; 4] = [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy];
    pub fn name(self) -> &'static str { ["Again", "Hard", "Good", "Easy"][self as usize] }
}

pub type Weights = [f32; 21];
/// What fits most people, from fsrs-rs.
pub const USUAL: Weights = [0.212, 1.2931, 2.3065, 8.2956, 6.4133, 0.8334, 3.0194, 0.001, 1.8722, 0.1666, 0.796, 1.4835, 0.0614, 0.2629, 1.6483, 0.6014, 1.8729, 0.5425, 0.0912, 0.0658, 0.1542];
/// How far each may go.
pub const REACH: [(f32, f32); 21] = [
    (0.001, 100.0), (0.001, 100.0), (0.001, 100.0), (0.001, 100.0), (1.0, 10.0), (0.001, 4.0), (0.001, 4.0), (0.001, 0.75), (0.0, 4.5), (0.0, 0.8), (0.001, 3.5),
    (0.001, 5.0), (0.001, 0.25), (0.001, 0.9), (0.0, 4.0), (0.0, 1.0), (1.0, 6.0), (0.0, 2.0), (0.0, 2.0), (0.01, 0.8), (0.1, 0.8),
];

/// How memory works, and how much of it I want to keep.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Memory { pub w: Weights, pub keep: f32 }

impl Default for Memory { fn default() -> Memory { Memory { w: USUAL, keep: 0.9 } } }

impl Memory {
    fn factor(&self) -> f32 { (0.9f32.ln() / -self.w[20]).exp() - 1.0 }

    /// The chance of knowing a card `days` after the last review.
    pub fn recall(&self, days: f32, stable: f32) -> f32 { (days / stable * self.factor() + 1.0).powf(-self.w[20]) }

    fn days(&self, stable: f32) -> f32 { stable / self.factor() * (self.keep.clamp(0.7, 0.99).powf(-1.0 / self.w[20]) - 1.0) }

    fn first_hard(&self, g: f32) -> f32 { self.w[4] - (self.w[5] * (g - 1.0)).exp() + 1.0 }

    /// What's known of a card after an answer, from what was known `days` ago. `was` is stability
    /// and difficulty, or nothing for a new card.
    pub fn step(&self, was: Option<(f32, f32)>, days: f32, grade: usize) -> (f32, f32) {
        let (w, g) = (&self.w, grade as f32);
        let Some((s, d)) = was else { return (w[grade - 1].clamp(0.001, LONGEST), self.first_hard(g).clamp(1.0, 10.0)) };
        let (s, d) = (s.clamp(0.001, LONGEST), d.clamp(1.0, 10.0));
        let next = if days < SITTING {
            let k = (w[17] * (g - 3.0 + w[18])).exp() * s.powf(-w[19]);
            s * if grade >= 3 { k.max(1.0) } else { k }
        } else {
            let r = self.recall(days, s);
            if grade == 1 {
                let lapsed = w[11] * d.powf(-w[12]) * ((s + 1.0).powf(w[13]) - 1.0) * ((1.0 - r) * w[14]).exp();
                lapsed.min(s / (w[17] * w[18]).exp())
            } else {
                let k = match grade { 2 => w[15], 4 => w[16], _ => 1.0 };
                s * (w[8].exp() * (11.0 - d) * s.powf(-w[9]) * (((1.0 - r) * w[10]).exp() - 1.0) * k + 1.0)
            }
        };
        let moved = d + (10.0 - d) * (-w[6] * (g - 3.0)) / 9.0;
        (next.clamp(0.001, LONGEST), (w[7] * (self.first_hard(4.0) - moved) + moved).clamp(1.0, 10.0))
    }

    /// What FSRS would make of a card that's only been through SM-2.
    pub fn by_ease(&self, ease: f32, interval: f32) -> (f32, f32) {
        let s = interval.max(0.1);
        let d = 11.0 - (ease - 1.0) / (self.w[8].exp() * s.powf(-self.w[9]) * (0.1 * self.w[10]).exp_m1());
        (s, if d.is_finite() { d.clamp(1.0, 10.0) } else { 5.0 })
    }
}

impl Sched {
    fn known(&self, m: &Memory) -> Option<(f32, f32)> {
        if self.stable > 0.0 { Some((self.stable, self.hard)) } else { (self.interval > 0.0).then(|| m.by_ease(self.ease, self.interval)) }
    }

    /// When it was last seen. Cards from before that was kept have it worked out from when they're due.
    pub fn seen(&self) -> i64 { if self.last > 0 { self.last } else { self.due - (self.interval * DAY) as i64 } }

    /// The chance I'd know it now, once it's been reviewed.
    #[cfg(test)]
    pub fn recall(&self, m: &Memory, now: i64) -> Option<f32> { self.known(m).map(|(s, _)| m.recall(((now - self.seen()) as f32 / DAY).max(0.0), s)) }

    pub fn graded(self, g: Grade, now: i64, m: &Memory) -> Sched {
        let was = self.known(m);
        let since = ((now - self.seen()) as f32 / DAY).max(0.0);
        let at = |g: Grade| m.step(was, since, g as usize + 1);
        let (stable, hard) = at(g);
        let mut s = Sched { stable, hard, last: now, ..self };
        if g == Grade::Again {
            s.lapses += u32::from(s.reps > 0);
            (s.reps, s.interval, s.due) = (0, 0.0, now + MIN);
            return s;
        }
        // An easier answer never brings a card back as soon as a harder one.
        let days = |g: Grade| m.days(at(g).0).round().clamp(1.0, 3650.0);
        let hard = days(Grade::Hard).min(days(Grade::Good));
        let good = days(Grade::Good).max(hard + 1.0);
        s.interval = match g { Grade::Hard => hard, Grade::Easy => days(Grade::Easy).max(good + 1.0), _ => good };
        s.reps += 1;
        s.due = now + (s.interval * DAY) as i64;
        s
    }
}

/// `45m`, `3h`, `12d`, `4mo`, `2.1y`.
pub fn span(ms: i64) -> String {
    let m = (ms.max(0) as f32 / MIN as f32).round();
    match m {
        m if m < 60.0 => format!("{}m", m.max(1.0)),
        m if m < 1440.0 => format!("{}h", (m / 60.0).round()),
        m if m < 1440.0 * 60.0 => format!("{}d", (m / 1440.0).round()),
        m if m < 1440.0 * 365.0 => format!("{}mo", (m / 43_200.0).round()),
        m => format!("{:.1}y", m / 525_600.0),
    }
}

// Fitting it to me.

/// One card's answers in order: days since the one before, and the grade from 1 to 4.
pub type History = Vec<(f32, u8)>;

/// Answers after a day or more: the ones that say something about forgetting.
pub fn telling(all: &[History]) -> usize { all.iter().flat_map(|h| h.iter().skip(1)).filter(|r| r.0 >= SITTING).count() }

/// The fewest of those worth fitting to.
pub const ENOUGH: usize = 400;

/// Answers past which more of them only take longer.
const PLENTY: usize = 40_000;

/// How badly the numbers guess whether I'd know each card, lower is better.
fn miss(all: &[&History], w: &Weights) -> f32 {
    let m = Memory { w: *w, keep: 0.9 };
    let (mut sum, mut n) = (0.0f64, 0usize);
    for h in all {
        let mut s = None;
        for &(days, g) in *h {
            if let Some((stable, _)) = s && days >= SITTING {
                let r = m.recall(days, stable).clamp(1e-4, 1.0 - 1e-4);
                sum -= f64::from(if g > 1 { r.ln() } else { (1.0 - r).ln() });
                n += 1;
            }
            s = Some(m.step(s, days, usize::from(g.clamp(1, 4))));
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// What came of fitting: the numbers, and how badly these and the usual ones guess answers that
/// weren't fitted to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fit { pub w: Weights, pub mine: f32, pub usual: f32 }

fn descend(all: &[&History], rounds: usize) -> Weights {
    // Stays near the usual numbers unless there are answers enough to say otherwise.
    let pull = 2.0 / all.iter().map(|h| h.len() - 1).sum::<usize>().max(1) as f32;
    let span: Vec<f32> = USUAL.iter().map(|w| w.abs() * 0.5 + 0.02).collect();
    let cost = |x: &[f32; 21]| {
        let w: Weights = std::array::from_fn(|i| (USUAL[i] + x[i] * span[i]).clamp(REACH[i].0, REACH[i].1));
        miss(all, &w) + pull * x.iter().map(|v| v * v).sum::<f32>()
    };
    let (mut x, mut a, mut b) = ([0.0f32; 21], [0.0f32; 21], [0.0f32; 21]);
    let mut best = (cost(&x), x);
    for t in 1..=rounds {
        let grad: [f32; 21] = std::array::from_fn(|i| { let e = 0.02; let (mut p, mut q) = (x, x); p[i] += e; q[i] -= e; (cost(&p) - cost(&q)) / (2.0 * e) });
        let rate = 0.08 * (1.0 - t as f32 / rounds as f32 * 0.8);
        for i in 0..21 {
            a[i] = 0.9 * a[i] + 0.1 * grad[i];
            b[i] = 0.99 * b[i] + 0.01 * grad[i] * grad[i];
            x[i] -= rate * (a[i] / (1.0 - 0.9f32.powi(t as i32))) / ((b[i] / (1.0 - 0.99f32.powi(t as i32))).sqrt() + 1e-6);
        }
        let c = cost(&x);
        if c < best.0 { best = (c, x); }
    }
    std::array::from_fn(|i| (USUAL[i] + best.1[i] * span[i]).clamp(REACH[i].0, REACH[i].1))
}

/// Fits the numbers to my own answers. Every fifth card is kept back to see whether they really
/// guess better. `None` when they don't, or there's too little to go on.
pub fn fit(all: &[History]) -> Option<Fit> {
    let n = telling(all);
    if n < ENOUGH { return None; }
    // Of a very long list, cards spread evenly through it.
    let all: Vec<&History> = all.iter().filter(|h| h.len() > 1).step_by(n.div_ceil(PLENTY)).collect();
    let back: Vec<&History> = all.iter().skip(4).step_by(5).copied().collect();
    let rest: Vec<&History> = all.iter().enumerate().filter(|(i, _)| i % 5 != 4).map(|h| *h.1).collect();
    let tried = descend(&rest, 60);
    let (mine, usual) = (miss(&back, &tried), miss(&back, &USUAL));
    (mine < usual).then(|| Fit { w: descend(&all, 60), mine, usual })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_agrees_with_the_reference() {
        // From fsrs-rs: again, then good after 0, 1, 3, 8 and 21 days.
        let run = |w: Weights| { let m = Memory { w, keep: 0.9 }; [(0.0, 1), (0.0, 3), (1.0, 3), (3.0, 3), (8.0, 3), (21.0, 3)].iter().fold(None, |s, &(d, g)| Some(m.step(s, d, g))).unwrap() };
        let (s, d) = run(USUAL);
        assert!((s - 53.62691).abs() < 2e-3 && (d - 6.3574867).abs() < 1e-4, "{s} {d}");
        let mut w = USUAL;
        (w[17], w[18], w[19]) = (0.0, 0.0, 0.0);
        assert!((run(w).0 - 53.335106).abs() < 2e-3);
        let days = [0.7, 0.8, 0.9].map(|keep| Memory { keep, ..Memory::default() }.days(1.0).round());
        assert_eq!(days, [9.0, 3.0, 1.0]);
    }

    #[test]
    fn good_answers_space_out_and_a_lapse_starts_over() {
        let m = Memory::default();
        let (mut s, mut last, mut now) = (Sched::default(), 0.0, 1_000);
        for _ in 0..5 {
            s = s.graded(Grade::Good, now, &m);
            assert!(s.interval > last, "{} then {}", last, s.interval);
            (last, now) = (s.interval, s.due);
        }
        assert!((s.recall(&m, s.due).unwrap() - 0.9).abs() < 0.02, "it's due when there's a 90% chance of knowing it");
        let lapsed = s.graded(Grade::Again, now, &m);
        assert_eq!((lapsed.reps, lapsed.lapses, lapsed.due), (0, 1, now + MIN));
        assert!(lapsed.stable < s.stable && lapsed.hard > s.hard);
        let back = lapsed.graded(Grade::Good, now + MIN, &m);
        assert!(back.interval >= 1.0 && back.interval < s.interval / 2.0, "{}", back.interval);
    }

    #[test]
    fn grades_order_the_next_interval() {
        for (reps, stable) in [(0, 0.0), (1, 2.0), (3, 10.0), (9, 200.0)] {
            let s = Sched { interval: stable, stable, hard: 5.0, reps, last: 0, due: (stable * DAY) as i64, ..Sched::default() };
            let [a, h, g, e] = Grade::ALL.map(|g| s.graded(g, s.due, &Memory::default()).due);
            assert!(a < h && h < g && g < e, "{a} {h} {g} {e}");
        }
    }

    #[test]
    fn a_card_from_before_keeps_its_place() {
        let old: Sched = serde_json::from_str(r#"{"due":864000000,"interval":10.0,"ease":2.5,"reps":3,"lapses":0}"#).unwrap();
        assert_eq!(old.seen(), 0);
        let next = old.graded(Grade::Good, old.due, &Memory::default());
        assert!((15.0..50.0).contains(&next.interval), "ten days goes on to {}", next.interval);
    }

    #[test]
    fn it_learns_a_memory_that_is_not_the_usual_one() {
        // Someone who forgets three times as fast, simulated.
        let mut truth = USUAL;
        for w in &mut truth[..4] { *w /= 3.0; }
        truth[8] -= 0.7;
        let (real, mut seed) = (Memory { w: truth, keep: 0.9 }, 5u64);
        let mut roll = || {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
        };
        let all: Vec<History> = (0..900).map(|_| {
            let (mut h, mut s) = (vec![(0.0, 3u8)], real.step(None, 0.0, 3));
            for i in 0..7 { let d = (1.0 + roll() * 2.5f32.powi(i.min(4))).round(); let g = if roll() < real.recall(d, s.0) { 3 } else { 1 }; h.push((d, g)); s = real.step(Some(s), d, usize::from(g)); }
            h
        }).collect();
        let r: Vec<&History> = all.iter().collect();
        let gain = |w: &Weights| miss(&r, &USUAL) - miss(&r, w);
        let f = fit(&all).expect("6,300 answers are enough");
        assert!(f.mine < f.usual, "{} against {}", f.mine, f.usual);
        assert!(gain(&f.w) > gain(&truth) * 0.6, "it finds most of what there is to find: {} of {}", gain(&f.w), gain(&truth));
        assert!(f.w[2] < USUAL[2] * 0.75, "a first good answer lasts {} days", f.w[2]);
        assert_eq!(fit(&all[..20]), None, "too few to go on");
    }

    #[test]
    fn spans_read_short() {
        assert_eq!([MIN, 3 * 60 * MIN, 12 * 1440 * MIN].map(span), ["1m", "3h", "12d"]);
    }
}
