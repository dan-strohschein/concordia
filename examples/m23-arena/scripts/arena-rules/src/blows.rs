//! What each action means here: how long it takes, whom it reaches and how much it hurts. The
//! engine only knows the names. Times are in ticks, 60 a second.

use concordia_core::math::Vec3;

/// Whom a blow reaches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    /// Everyone in front, this many metres away.
    Front(f32),
    /// Everyone in a circle on the ground, warned of from the start of the wind-up.
    Ground {
        /// Metres ahead of the fighter.
        ahead: f32,
        /// Metres across, halved.
        radius: f32,
    },
    /// Whoever the arrow meets, at this speed.
    Arrow(f32),
    /// Nobody: this many swarmers come instead.
    Summon(u32),
}

/// An action's rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    /// Ticks before it lands; it can be interrupted meanwhile.
    pub wind_up: u32,
    /// Ticks after it before the fighter is free.
    pub recover: u32,
    /// Health it takes.
    pub damage: f32,
    /// Whom it reaches.
    pub reach: Reach,
    /// Stops the wind-up of whoever it hits.
    pub interrupts: bool,
}

const fn rule(wind_up: u32, recover: u32, damage: f32, reach: Reach) -> Rule {
    Rule {
        wind_up,
        recover,
        damage,
        reach,
        interrupts: false,
    }
}

/// The rules of `action` (none: this game has no such action).
pub fn rule_of(action: &str) -> Option<Rule> {
    Some(match action {
        "quick" => rule(6, 10, 10.0, Reach::Front(2.4)),
        "heavy" => Rule {
            interrupts: true,
            ..rule(22, 20, 25.0, Reach::Front(2.8))
        },
        "bite" => rule(20, 18, 5.0, Reach::Front(1.9)),
        "shove" => rule(24, 24, 9.0, Reach::Front(2.1)),
        "slam" => rule(
            56,
            40,
            25.0,
            Reach::Ground {
                ahead: 1.6,
                radius: 2.4,
            },
        ),
        "shoot" => rule(40, 20, 10.0, Reach::Arrow(14.0)),
        "strike" => rule(18, 18, 10.0, Reach::Front(2.3)),
        "howl" => rule(45, 20, 0.0, Reach::Summon(2)),
        "crush" => rule(
            62,
            36,
            30.0,
            Reach::Ground {
                ahead: 2.0,
                radius: 3.2,
            },
        ),
        "rally" => rule(50, 30, 0.0, Reach::Summon(3)),
        "flurry" => rule(18, 14, 12.0, Reach::Front(2.8)),
        _ => return None,
    })
}

/// `v` without its height.
pub fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// The level direction from `a` to `b` (+Z when they are in one place).
pub fn heading(a: Vec3, b: Vec3) -> Vec3 {
    let way = flat(b - a);
    match way.length() {
        l if l > 1e-3 => way / l,
        _ => Vec3::new(0.0, 0.0, 1.0),
    }
}

/// Whether `there` is within `reach` metres of `from` and no more than 60° off `aim`.
pub fn in_front(from: Vec3, aim: Vec3, there: Vec3, reach: f32) -> bool {
    let away = flat(there - from).length();
    away <= reach && (away < 0.6 || heading(from, there).dot(aim) >= 0.5)
}

/// Whether `there` is in the circle around `middle`.
pub fn in_circle(middle: Vec3, radius: f32, there: Vec3) -> bool {
    flat(there - middle).length() <= radius
}

/// How far `there` is from the way an arrow went, `from` to `to`.
pub fn passes(from: Vec3, to: Vec3, there: Vec3) -> f32 {
    let (way, off) = (flat(to - from), flat(there - from));
    let long = way.dot(way).max(1e-6);
    (off - way * (off.dot(way) / long).clamp(0.0, 1.0)).length()
}
