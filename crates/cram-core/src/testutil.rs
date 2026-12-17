//! Test fixtures.

use crate::{Card, CardKind, Clock, Course, CourseSettings, DAY, Gating, HOUR, Memory, Ms, Phase, Prereq, Unit, fsrs};
use contract::{Origin, PrimingStatus, Visibility};

/// 2026-12-07 (a Monday) 10:00 UTC.
pub const NOW: Ms = 20_794 * DAY + 10 * HOUR;

pub fn clock() -> Clock {
    Clock { now: NOW, offset_min: 0 }
}

pub fn course(exam_at: Option<Ms>) -> Course {
    Course {
        id: "c".into(),
        title: "Calculus III".into(),
        subject: "MATH 251".into(),
        exam_at,
        exam_label: "Final exam".into(),
        settings: CourseSettings {
            target_retention: 0.9,
            daily_minutes: [60; 7],
            mastery_threshold: 0.8,
            gating: Gating::Strict,
            new_cards_per_day: 20,
            session_minutes: 20,
            mock_exam_days_before: 3,
            ask_confidence: true,
            typed_answers: false,
            model: String::new(),
            effort: contract::Effort::Normal,
            question_types: contract::QuestionTypes::MultipleChoice,
            bedtime: "23:30".into(),
            wake: "07:30".into(),
            look: None,
        },
        created_at: NOW - 30 * DAY,
        origin: None,
        share: None,
        priming: PrimingStatus::NotStarted,
        visibility: Visibility::Private,
        quick: false,
    }
}

pub fn unit(id: &str, module: &str, weight: u8, created_at: Ms) -> Unit {
    Unit {
        id: id.into(),
        course_id: "c".into(),
        title: format!("Unit {id}"),
        summary: String::new(),
        objectives: vec![format!("{id} objective")],
        est_minutes: 45,
        weight,
        source_refs: vec![],
        module: module.into(),
        pos: None,
        tested_out: false,
        mastered_at: None,
        started_at: None,
        prior: None,
        flag: None,
        struggling: false,
        level: 1,
        created_at,
    }
}

pub fn edge(from: &str, to: &str) -> Prereq {
    Prereq { from: from.into(), to: to.into() }
}

pub fn new_card(id: &str, unit_id: &str) -> Card {
    Card {
        id: id.into(),
        unit_id: unit_id.into(),
        kind: CardKind::Basic,
        front: format!("front {id}"),
        back: format!("back {id}"),
        explanation: String::new(),
        hint: String::new(),
        source_locator: String::new(),
        provenance: None,
        memory: fsrs::new_memory(NOW - 10 * DAY),
        suspended: false,
        leech: false,
        origin: Origin::Agent,
        created_at: NOW - 10 * DAY,
    }
}

/// A Review-phase card last reviewed `days_ago` with the given stability (fast trace 0.8× it), due `stability` days
/// after that review.
pub fn reviewed_card(id: &str, unit_id: &str, stability: f64, days_ago: f64) -> Card {
    let last = NOW - (days_ago * DAY as f64) as Ms;
    Card {
        memory: Memory {
            phase: Phase::Review,
            stability,
            difficulty: 5.0,
            due: last + (stability * DAY as f64) as Ms,
            last_review: Some(last),
            reps: 3,
            lapses: 0,
            stability_fast: 0.8 * stability,
            model: crate::fsrs::MODEL,
        },
        ..new_card(id, unit_id)
    }
}
