use super::*;
use crate::testutil::{NOW, course, edge, new_card, reviewed_card, unit};
use crate::{DAY, fsrs};
use contract::{
    Answer, ChatStatus, Familiarity, GradedBy, Origin, PrimingStatus, Prior, PriorSource, Provenance, Question,
    QuizConfig, SourceRef,
};

/// An in-memory course that applies plans the way the server does.
#[derive(Clone)]
struct Local {
    course: Course,
    units: Vec<Unit>,
    prereqs: Vec<Prereq>,
    cards: Vec<Card>,
    quizzes: Vec<Quiz>,
    sources: Vec<Source>,
    chats: Vec<(Chat, Vec<ChatMessage>)>,
    chat_list: Vec<Chat>,
    checkpoints: Vec<CheckpointResult>,
    origins: Origins,
    next: u32,
}

impl Local {
    fn empty() -> Self {
        Local {
            course: Course { id: "imported".into(), ..course(None) },
            units: vec![],
            prereqs: vec![],
            cards: vec![],
            quizzes: vec![],
            sources: vec![],
            chats: vec![],
            chat_list: vec![],
            checkpoints: vec![],
            origins: Origins::new(),
            next: 0,
        }
    }

    fn imported(b: &Bundle) -> Self {
        let mut l = Local::empty();
        let (plan, _) = plan_merge(&l.view(), b);
        l.apply(&plan);
        l
    }

    fn view(&self) -> LocalCourse<'_> {
        LocalCourse {
            course: &self.course,
            units: &self.units,
            prereqs: &self.prereqs,
            cards: &self.cards,
            quizzes: &self.quizzes,
            sources: &self.sources,
            chats: &self.chat_list,
            checkpoints: &self.checkpoints,
            origins: &self.origins,
        }
    }

    fn content(&self) -> CourseContent<'_> {
        CourseContent {
            course: &self.course,
            units: &self.units,
            prereqs: &self.prereqs,
            cards: &self.cards,
            quizzes: &self.quizzes,
            sources: &self.sources,
            chats: &self.chats,
            origins: &self.origins,
        }
    }

    fn fresh(&mut self, prefix: &str) -> Id {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    fn track(&mut self, id: &str, key: &str, hash: String) {
        self.origins.insert(id.to_owned(), OriginRef { key: key.to_owned(), hash });
    }

    fn id_of(&self, key: &str, ids: impl Iterator<Item = Id>) -> Option<Id> {
        ids.into_iter().find(|id| self.origins.get(id).is_some_and(|o| o.key == key))
    }

    fn provenance(&self, c: &SharedCard) -> Option<Provenance> {
        let p = c.provenance.as_ref()?;
        let source_id = self.id_of(&p.source_key, self.sources.iter().map(|s| s.id.clone()))?;
        Some(Provenance { source_id, page: p.page, quote: p.quote.clone() })
    }

    fn unit_id(&self, key: &str) -> Id {
        self.id_of(key, self.units.iter().map(|u| u.id.clone())).expect("unit by key")
    }

    fn unit_by_title(&self, title: &str) -> &Unit {
        self.units.iter().find(|u| u.title == title).expect("unit by title")
    }

    fn resolve(&self, r: &UnitRef) -> Id {
        match r {
            UnitRef::Local(id) => id.clone(),
            UnitRef::New(key) => self.unit_id(key),
        }
    }

    fn apply(&mut self, p: &MergePlan) {
        for s in &p.sources_add {
            let id = self.fresh("s");
            self.sources.push(Source {
                id: id.clone(),
                course_id: self.course.id.clone(),
                name: s.name.clone(),
                kind: s.kind,
                path: String::new(),
                bytes: s.bytes,
                added_at: NOW,
                accepted: true,
                priority: false,
                note: String::new(),
            });
            self.track(&id, &s.key, source_hash(s));
        }
        for id in &p.units_delete {
            self.units.retain(|u| &u.id != id);
            self.cards.retain(|c| &c.unit_id != id);
            self.prereqs.retain(|e| &e.from != id && &e.to != id);
        }
        for id in &p.detach {
            self.origins.remove(id);
        }
        let source_refs = |l: &Local, u: &SharedUnit| -> Vec<SourceRef> {
            u.source_refs
                .iter()
                .filter_map(|r| {
                    l.id_of(&r.source_key, l.sources.iter().map(|s| s.id.clone()))
                        .map(|source_id| SourceRef { source_id, locator: r.locator.clone() })
                })
                .collect()
        };
        for u in &p.units_add {
            let id = self.fresh("u");
            let refs = source_refs(self, u);
            self.units.push(Unit {
                id: id.clone(),
                course_id: self.course.id.clone(),
                title: u.title.clone(),
                summary: u.summary.clone(),
                objectives: u.objectives.clone(),
                est_minutes: u.est_minutes,
                weight: u.weight,
                source_refs: refs,
                module: u.module.clone(),
                pos: None,
                tested_out: false,
                mastered_at: None,
                started_at: None,
                prior: None,
                flag: None,
                struggling: false,
                level: 1,
                created_at: NOW,
            });
            self.track(&id, &u.key, unit_hash(u));
        }
        for (id, u) in &p.units_update {
            let refs = source_refs(self, u);
            let x = self.units.iter_mut().find(|x| &x.id == id).expect("updated unit");
            x.title = u.title.clone();
            x.summary = u.summary.clone();
            x.objectives = u.objectives.clone();
            x.est_minutes = u.est_minutes;
            x.weight = u.weight;
            x.module = u.module.clone();
            x.source_refs = refs;
            self.track(id, &u.key, unit_hash(u));
        }
        for (id, hash) in &p.rehash {
            self.origins.get_mut(id).expect("rehashed").hash = hash.clone();
        }
        for e in &p.prereqs_remove {
            self.prereqs.retain(|x| x != e);
        }
        for (f, t) in &p.prereqs_add {
            let e = Prereq { from: self.resolve(f), to: self.resolve(t) };
            self.prereqs.push(e);
        }
        for id in &p.cards_delete {
            self.cards.retain(|c| &c.id != id);
        }
        for id in &p.cards_suspend {
            self.cards.iter_mut().find(|c| &c.id == id).expect("suspended card").suspended = true;
        }
        for (unit, c) in &p.cards_add {
            let id = self.fresh("k");
            let unit_id = self.resolve(unit);
            self.cards.push(Card {
                id: id.clone(),
                unit_id,
                kind: c.kind,
                front: c.front.clone(),
                back: c.back.clone(),
                explanation: c.explanation.clone(),
                hint: c.hint.clone(),
                source_locator: c.source_locator.clone(),
                provenance: self.provenance(c),
                memory: fsrs::new_memory(NOW),
                suspended: c.suspended,
                leech: false,
                origin: Origin::Agent,
                created_at: NOW,
            });
            self.track(&id, &c.key, card_hash(c));
        }
        for (id, c) in &p.cards_update {
            let provenance = self.provenance(c);
            let x = self.cards.iter_mut().find(|x| &x.id == id).expect("updated card");
            x.kind = c.kind;
            x.front = c.front.clone();
            x.back = c.back.clone();
            x.explanation = c.explanation.clone();
            x.hint = c.hint.clone();
            x.source_locator = c.source_locator.clone();
            x.provenance = provenance;
            self.track(id, &c.key, card_hash(c));
        }
        for q in &p.quizzes_add {
            let id = self.fresh("q");
            let unit_ids = q.config.unit_keys.iter().map(|k| self.unit_id(k)).collect();
            let questions = q
                .questions
                .iter()
                .map(|x| Question {
                    id: x.id.clone(),
                    unit_id: self.unit_id(&x.unit_key),
                    kind: x.kind,
                    prompt: x.prompt.clone(),
                    choices: x.choices.clone(),
                    answer: x.answer.clone(),
                    tolerance: x.tolerance,
                    explanation: x.explanation.clone(),
                    objective: x.objective.clone(),
                    difficulty: x.difficulty,
                })
                .collect();
            let c = &q.config;
            self.quizzes.push(Quiz {
                id: id.clone(),
                course_id: self.course.id.clone(),
                title: q.title.clone(),
                config: QuizConfig {
                    kind: c.kind,
                    unit_ids,
                    include_prereqs: c.include_prereqs,
                    count: c.count,
                    auto_count: false,
                    kinds: c.kinds.clone(),
                    difficulty: c.difficulty,
                    time_limit_min: c.time_limit_min,
                    pass_mark: c.pass_mark,
                    feedback: c.feedback,
                    ask_confidence: c.ask_confidence,
                    shuffle: c.shuffle,
                    instructions: c.instructions.clone(),
                    effort: None,
                    level: None,
                    fixes: None,
                },
                status: QuizStatus::Ready,
                plan: Vec::new(),
                questions,
                answers: vec![],
                score: None,
                passed: None,
                created_at: NOW,
                started_at: None,
                finished_at: None,
                error: String::new(),
            });
            self.track(&id, &q.key, quiz_hash(q));
        }
        let mut chat_ids: Vec<(String, Id)> = Vec::new();
        for c in &p.chats_add {
            let id = self.fresh("h");
            chat_ids.push((c.key.clone(), id.clone()));
            self.track(&id, &c.key, chat_hash(c));
        }
        for c in &p.chats_add {
            let id = chat_ids.iter().find(|(k, _)| k == &c.key).map(|(_, id)| id.clone()).expect("chat id");
            let parent_id =
                c.parent_key.as_ref().and_then(|k| chat_ids.iter().find(|(x, _)| x == k)).map(|x| x.1.clone());
            let chat = Chat {
                id: id.clone(),
                course_id: self.course.id.clone(),
                title: c.title.clone(),
                role: c.role,
                unit_ids: c.unit_keys.iter().map(|k| self.unit_id(k)).collect(),
                parent_id,
                excerpt: c.excerpt.clone(),
                branch_message_id: None,
                effort: contract::Effort::Normal,
                mode: None,
                strictness: None,
                status: ChatStatus::Idle,
                error: String::new(),
                created_at: NOW,
                updated_at: NOW,
            };
            let messages = c
                .messages
                .iter()
                .enumerate()
                .map(|(i, m)| ChatMessage {
                    id: format!("{id}-m{i}"),
                    chat_id: id.clone(),
                    author: m.author,
                    text: m.text.clone(),
                    tool: m.tool.clone(),
                    widget: m.widget.clone(),
                    at: m.at,
                    entry_id: String::new(),
                    lesson: None,
                    outline: None,
                    images: vec![],
                })
                .collect();
            self.chat_list.push(chat.clone());
            self.chats.push((chat, messages));
        }
        if let Some((at, label)) = &p.exam {
            self.course.exam_at = Some(*at);
            self.course.exam_label = label.clone();
        }
    }
}

const BOOK_PATH: &str = "/home/me/.local/share/cram/courses/c/sources/stewart.pdf";

fn options() -> ShareOptions {
    ShareOptions {
        unit_ids: vec![],
        include_quizzes: true,
        include_sources: false,
        include_chats: true,
        include_exam_date: true,
        author: "Michael".into(),
        note: "Final review".into(),
    }
}

/// The sharer's course: a → b → c, one card each (b has two), a done quiz, a source, a chat; with progress.
fn sharer() -> Local {
    let mut l = Local::empty();
    l.course = Course { id: "c".into(), exam_at: Some(NOW + 20 * DAY), ..course(None) };
    l.course.settings.model = "secret/model".into();
    l.sources = vec![Source {
        id: "src".into(),
        course_id: "c".into(),
        name: "stewart.pdf".into(),
        kind: SourceKind::Textbook,
        path: BOOK_PATH.into(),
        bytes: 1234,
        added_at: NOW,
        accepted: true,
        priority: false,
        note: String::new(),
    }];
    let mut a = unit("a", "Vectors", 2, NOW - 3 * DAY);
    a.source_refs = vec![SourceRef { source_id: "src".into(), locator: "ch. 12".into() }];
    a.started_at = Some(NOW - DAY);
    a.mastered_at = Some(NOW - DAY);
    l.units = vec![a, unit("b", "Vectors", 3, NOW - 2 * DAY), unit("c", "Integrals", 1, NOW - DAY)];
    l.prereqs = vec![edge("a", "b"), edge("b", "c")];
    l.cards = vec![reviewed_card("ka", "a", 5.0, 1.0), new_card("kb1", "b"), new_card("kb2", "b"), new_card("kc", "c")];
    let question = |id: &str, unit_id: &str| Question {
        id: id.into(),
        unit_id: unit_id.into(),
        kind: QuestionKind::Short,
        prompt: format!("prompt {id}"),
        choices: vec![],
        answer: "model answer".into(),
        tolerance: 0.0,
        explanation: String::new(),
        objective: String::new(),
        difficulty: 2,
    };
    l.quizzes = vec![Quiz {
        id: "quiz".into(),
        course_id: "c".into(),
        title: "Checkpoint: Unit a".into(),
        config: QuizConfig {
            kind: QuizKind::Checkpoint,
            unit_ids: vec!["a".into()],
            include_prereqs: false,
            count: 1,
            auto_count: false,
            kinds: vec![QuestionKind::Short],
            difficulty: Difficulty::Mixed,
            time_limit_min: None,
            pass_mark: 0.8,
            feedback: FeedbackTiming::Immediate,
            ask_confidence: true,
            shuffle: false,
            instructions: String::new(),
            effort: None,
            level: None,
            fixes: None,
        },
        status: QuizStatus::Done,
        plan: Vec::new(),
        questions: vec![question("q1", "a")],
        answers: vec![Answer {
            question_id: "q1".into(),
            response: "LEAKED-ANSWER".into(),
            confidence: None,
            sure: None,
            score: Some(1.0),
            feedback: "LEAKED-FEEDBACK".into(),
            graded_by: GradedBy::Auto,
            elapsed_ms: 1000,
            note: "LEAKED-NOTE".into(),
            pass: None,
            card_id: None,
        }],
        score: Some(1.0),
        passed: Some(true),
        created_at: NOW,
        started_at: Some(NOW),
        finished_at: Some(NOW),
        error: String::new(),
    }];
    let chat = Chat {
        id: "chat".into(),
        course_id: "c".into(),
        title: "Learning Unit a".into(),
        role: ChatRole::Tutor,
        unit_ids: vec!["a".into()],
        parent_id: None,
        excerpt: String::new(),
        branch_message_id: None,
        effort: contract::Effort::Normal,
        mode: None,
        strictness: None,
        status: ChatStatus::Idle,
        error: String::new(),
        created_at: NOW,
        updated_at: NOW,
    };
    let msg = |i: u32, author: Author, text: &str| ChatMessage {
        id: format!("m{i}"),
        chat_id: "chat".into(),
        author,
        text: text.into(),
        tool: None,
        widget: None,
        at: NOW + Ms::from(i),
        entry_id: format!("entry{i}"),
        lesson: None,
        outline: None,
        images: vec![],
    };
    l.chats = vec![(
        chat.clone(),
        vec![
            msg(1, Author::Learner, "Teach me vectors"),
            msg(2, Author::Agent, &format!("Open {BOOK_PATH} at chapter 12.")),
        ],
    )];
    l.chat_list = vec![chat];
    l.checkpoints = vec![CheckpointResult { unit_id: "a".into(), score: 1.0, passed: true, at: NOW }];
    l
}

fn bundle_json(b: &Bundle) -> String {
    serde_json::to_string(&(&b.manifest, &b.course, &b.units, &b.prereqs, &b.cards, &b.quizzes, &b.sources, &b.chats))
        .expect("bundle serializes")
}

fn upstream_unit_mut<'a>(b: &'a mut Bundle, key: &str) -> &'a mut SharedUnit {
    b.units.iter_mut().find(|u| u.key == key).expect("upstream unit")
}

fn upstream_card_mut<'a>(b: &'a mut Bundle, key: &str) -> &'a mut SharedCard {
    b.cards.iter_mut().find(|c| c.key == key).expect("upstream card")
}

#[test]
fn entries_are_camel_case() {
    let b = export(&sharer().content(), &options(), 1, NOW);
    let json = bundle_json(&b);
    for field in ["\"createdAt\"", "\"examDate\"", "\"estMinutes\"", "\"sourceRefs\"", "\"sourceKey\"", "\"unitKey\""] {
        assert!(json.contains(field), "{field} missing");
    }
    assert_eq!(b.manifest.format, "cram-course");
    assert_eq!(b.manifest.counts, Counts { units: 3, cards: 4, quizzes: 1, sources: 1, chats: 1 });
    assert_eq!(b.manifest.modules, vec!["Vectors".to_owned(), "Integrals".to_owned()]);
}

#[test]
fn export_never_leaks_progress_paths_or_machine_settings() {
    let b = export(&sharer().content(), &options(), 1, NOW);
    let json = bundle_json(&b);
    for leak in [
        "/home/me",
        "LEAKED-ANSWER",
        "LEAKED-FEEDBACK",
        "LEAKED-NOTE",
        "secret/model",
        "stability",
        "lastReview",
        "startedAt",
        "masteredAt",
        "testedOut",
        "\"pos\"",
        "entry1",
        "\"score\"",
        "\"memory\"",
        "\"reps\"",
    ] {
        assert!(!json.contains(leak), "bundle contains {leak}: {json}");
    }
    // The path in the chat became the file name.
    assert!(b.chats[0].messages[1].text.contains("Open stewart.pdf at chapter 12."));
    assert!(b.sources.iter().all(|s| !s.included), "sources are opt-in");
    let no_exam = export(&sharer().content(), &ShareOptions { include_exam_date: false, ..options() }, 1, NOW);
    assert_eq!(no_exam.course.exam_at, None);
}

#[test]
fn export_selection_drops_crossing_prereqs_and_out_of_scope_content() {
    let opts = ShareOptions { unit_ids: vec!["b".into(), "c".into()], ..options() };
    let b = export(&sharer().content(), &opts, 1, NOW);
    assert_eq!(b.units.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    assert_eq!(b.prereqs, vec![SharedPrereq { from: "b".into(), to: "c".into() }]);
    assert_eq!(b.cards.len(), 3);
    assert!(b.quizzes.is_empty(), "the quiz covers unit a");
    assert!(b.chats.is_empty(), "the chat is about unit a");
    assert!(b.sources.is_empty(), "only unit a cites the book");
    assert_eq!(validate(&b), Ok(()));
}

#[test]
fn first_import_adds_everything() {
    let b = export(&sharer().content(), &options(), 1, NOW);
    let empty = Local::empty();
    let (plan, report) = plan_merge(&empty.view(), &b);
    assert_eq!(report.units_added, vec!["Unit a", "Unit b", "Unit c"]);
    assert_eq!(report.cards_added, 4);
    assert_eq!(report.prereqs_added, 2);
    assert_eq!((report.quizzes_added, report.sources_added, report.chats_added), (1, 1, 1));
    assert!(report.units_updated.is_empty() && report.units_removed.is_empty() && report.units_kept.is_empty());
    assert_eq!(
        (report.cards_updated, report.cards_removed, report.kept_local_edits, report.prereqs_removed),
        (0, 0, 0, 0)
    );
    assert_eq!(plan.exam, Some((NOW + 20 * DAY, "Final exam".to_owned())));

    let mut l = Local::empty();
    l.apply(&plan);
    assert!(l.cards.iter().all(|c| c.memory.reps == 0 && c.memory.last_review.is_none()), "fresh progress");
    assert!(l.units.iter().all(|u| u.started_at.is_none() && u.mastered_at.is_none()));
    let a = l.unit_by_title("Unit a");
    assert_eq!(a.source_refs.len(), 1, "page refs point at the imported source");
    assert_eq!(l.quizzes[0].config.unit_ids, vec![a.id.clone()]);
    assert!(l.quizzes[0].answers.is_empty());
    // Applying the same revision again changes nothing.
    let (again, report) = plan_merge(&l.view(), &b);
    assert!(again.is_empty(), "{again:?}");
    assert_eq!(report, MergeReport::default());
}

#[test]
fn round_trip_keeps_content_hash() {
    let original = sharer();
    let b1 = export(&original.content(), &options(), 1, NOW);
    let imported = Local::imported(&b1);
    let b2 = export(&imported.content(), &options(), 1, NOW + DAY);
    assert_eq!(content_hash(&b1), content_hash(&b2));
    assert_eq!(b1.units, b2.units, "keys are the sharer's keys");
    // Re-sharing the import and importing that again is still the same content.
    let b3 = export(&Local::imported(&b2).content(), &options(), 1, NOW);
    assert_eq!(content_hash(&b1), content_hash(&b3));
    // Any content change moves the hash.
    let mut changed = b1.clone();
    changed.cards[0].back.push('!');
    assert_ne!(content_hash(&b1), content_hash(&changed));
}

#[test]
fn a_card_without_provenance_hashes_and_serializes_as_before() {
    let c = shared_card(&new_card("k", "a"), &Origins::new());
    assert_eq!(c.provenance, None);
    assert_eq!(card_hash(&c), hash_json(&(c.kind, &c.front, &c.back, &c.explanation, &c.hint, &c.source_locator)));
    let json = serde_json::to_string(&c).expect("json");
    assert!(!json.contains("provenance"), "{json}");
    // bundles from before provenance still read
    let back: SharedCard = serde_json::from_str(&json).expect("old card");
    assert_eq!(back, c);
}

#[test]
fn provenance_travels_with_its_source() {
    let mut l = sharer();
    let on_book = Provenance { source_id: "src".into(), page: Some(912), quote: "Suppose that z = f(x, y)".into() };
    l.cards[0].provenance = Some(on_book.clone());
    l.cards[1].provenance = Some(Provenance { source_id: "deleted".into(), page: None, quote: "gone".into() });
    let b = export(&l.content(), &options(), 1, NOW);
    let card = |key: &str| b.cards.iter().find(|c| c.key == key).expect("card");
    let src_key = &b.sources[0].key;
    assert_eq!(
        card("ka").provenance,
        Some(SharedProvenance { source_key: src_key.clone(), page: Some(912), quote: on_book.quote.clone() })
    );
    assert_eq!(card("kb1").provenance, None, "a source that isn't shared has nothing to point at");
    assert_ne!(card_hash(card("ka")), card_hash(&SharedCard { provenance: None, ..card("ka").clone() }));

    let imported = Local::imported(&b);
    let src = &imported.sources[0].id;
    let ka = imported.cards.iter().find(|c| c.provenance.is_some()).expect("ka");
    assert_eq!(ka.provenance, Some(Provenance { source_id: src.clone(), ..on_book }));
    assert_eq!(content_hash(&b), content_hash(&export(&imported.content(), &options(), 1, NOW)));
}

#[test]
fn upstream_text_change_is_applied_and_keeps_memory() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    // The learner reviewed card kb1.
    let kb1 = l.id_of("kb1", l.cards.iter().map(|c| c.id.clone())).expect("kb1");
    let reviewed = reviewed_card("x", "x", 3.0, 1.0).memory;
    l.cards.iter_mut().find(|c| c.id == kb1).expect("card").memory = reviewed;

    let mut b2 = b1.clone();
    b2.manifest.revision = 2;
    upstream_card_mut(&mut b2, "kb1").back = "a better answer".into();
    upstream_unit_mut(&mut b2, "b").summary = "Now with a summary.".into();
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.cards_updated, 1);
    assert_eq!(report.units_updated, vec!["Unit b"]);
    assert_eq!(report.kept_local_edits, 0);
    l.apply(&plan);
    let card = l.cards.iter().find(|c| c.id == kb1).expect("card");
    assert_eq!(card.back, "a better answer");
    assert_eq!(card.memory, reviewed, "updating text keeps memory");
    assert_eq!(l.unit_by_title("Unit b").summary, "Now with a summary.");
    // A third revision that changes the card again still applies (the origin hash moved with the update).
    let mut b3 = b2.clone();
    upstream_card_mut(&mut b3, "kb1").back = "the best answer".into();
    let (plan, report) = plan_merge(&l.view(), &b3);
    assert_eq!(report.cards_updated, 1);
    l.apply(&plan);
    assert_eq!(l.cards.iter().find(|c| c.id == kb1).expect("card").back, "the best answer");
}

#[test]
fn local_edits_are_kept() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    let kb1 = l.id_of("kb1", l.cards.iter().map(|c| c.id.clone())).expect("kb1");
    l.cards.iter_mut().find(|c| c.id == kb1).expect("card").front = "my own wording".into();
    let ub = l.unit_id("b");
    l.units.iter_mut().find(|u| u.id == ub).expect("unit").title = "My title".into();

    let mut b2 = b1.clone();
    upstream_card_mut(&mut b2, "kb1").front = "their new wording".into();
    upstream_unit_mut(&mut b2, "b").title = "Their title".into();
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.kept_local_edits, 2);
    assert_eq!((report.cards_updated, report.units_updated.len()), (0, 0));
    l.apply(&plan);
    assert_eq!(l.cards.iter().find(|c| c.id == kb1).expect("card").front, "my own wording");
    assert_eq!(l.units.iter().find(|u| u.id == ub).expect("unit").title, "My title");

    // A local edit with no upstream change is simply yours: nothing to report.
    let (plan, report) = plan_merge(&l.view(), &b1);
    assert!(plan.is_empty());
    assert_eq!(report.kept_local_edits, 0);

    // Upstream making the same edit as you: no conflict, the baseline moves.
    let mut same = b1.clone();
    upstream_card_mut(&mut same, "kb1").front = "my own wording".into();
    let (plan, report) = plan_merge(&l.view(), &same);
    assert_eq!(report.kept_local_edits, 0, "the unit title only changed here");
    assert_eq!(plan.rehash.len(), 1);
}

#[test]
fn removed_units_go_unless_they_have_progress_or_edits() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    // Unit a is started; unit c untouched.
    let ua = l.unit_id("a");
    l.units.iter_mut().find(|u| u.id == ua).expect("unit").started_at = Some(NOW);

    let mut b2 = b1.clone();
    b2.units.retain(|u| u.key != "a" && u.key != "c");
    b2.cards.retain(|c| c.unit_key == "b");
    b2.prereqs.clear();
    b2.quizzes.clear();
    b2.chats.clear();
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.units_kept, vec!["Unit a"]);
    assert_eq!(report.units_removed, vec!["Unit c"]);
    assert_eq!(report.prereqs_removed, 0, "a is yours now, so a → b stays; b → c goes with c");
    l.apply(&plan);
    assert!(l.units.iter().any(|u| u.id == ua), "started unit kept");
    assert!(!l.units.iter().any(|u| u.title == "Unit c"), "untouched unit removed");
    assert!(!l.origins.contains_key(&ua), "a kept unit becomes yours");
    assert!(!l.cards.iter().any(|c| c.front == "front kc"), "its cards went with it");
    // Next revision: nothing to say about a again.
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert!(plan.is_empty(), "{plan:?}");
    assert_eq!(report, MergeReport::default());
}

#[test]
fn removed_unit_with_checkpoint_or_own_card_is_kept() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    let uc = l.unit_id("c");
    l.checkpoints.push(CheckpointResult { unit_id: uc.clone(), score: 0.4, passed: false, at: NOW });
    let ub = l.unit_id("b");
    l.cards.push(new_card("mine", &ub));
    let mut b2 = b1.clone();
    b2.units.retain(|u| u.key == "a");
    b2.cards.retain(|c| c.unit_key == "a");
    b2.prereqs.clear();
    let (_, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.units_kept, vec!["Unit b", "Unit c"]);
    assert!(report.units_removed.is_empty());
}

#[test]
fn priors_and_priming_are_progress_never_shared() {
    let plain = export(&sharer().content(), &options(), 1, NOW);
    let mut primed = sharer();
    primed.course.priming = PrimingStatus::Done;
    for u in &mut primed.units {
        u.prior = Some(Prior {
            level: Familiarity::Partial,
            source: PriorSource::Asked,
            missed_objectives: vec!["LEAKED-PRIOR".into()],
            at: NOW,
        });
    }
    let b = export(&primed.content(), &options(), 1, NOW);
    assert_eq!(b, plain, "priors and priming change nothing in the bundle");
    let json = bundle_json(&b);
    for leak in ["LEAKED-PRIOR", "\"prior\"", "\"priming\"", "missedObjectives"] {
        assert!(!json.contains(leak), "bundle contains {leak}");
    }
    // Imported units arrive unprimed.
    assert!(Local::imported(&b).units.iter().all(|u| u.prior.is_none()));

    // A unit you primed is yours: when upstream removes it, it stays.
    let mut l = Local::imported(&plain);
    let uc = l.unit_id("c");
    l.units.iter_mut().find(|u| u.id == uc).expect("unit").prior =
        Some(Prior { level: Familiarity::Known, source: PriorSource::SelfRated, missed_objectives: vec![], at: NOW });
    let mut b2 = plain.clone();
    b2.units.retain(|u| u.key != "c");
    b2.cards.retain(|c| c.unit_key != "c");
    b2.prereqs.retain(|p| p.to != "c");
    let (_, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.units_kept, vec!["Unit c"]);
    assert!(report.units_removed.is_empty());
}

#[test]
fn removed_cards_reviewed_are_suspended_unreviewed_deleted() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    let id = |l: &Local, key: &str| l.id_of(key, l.cards.iter().map(|c| c.id.clone())).expect("card");
    let (kb1, kb2) = (id(&l, "kb1"), id(&l, "kb2"));
    l.cards.iter_mut().find(|c| c.id == kb1).expect("card").memory = reviewed_card("x", "x", 3.0, 1.0).memory;

    let mut b2 = b1.clone();
    b2.cards.retain(|c| c.key != "kb1" && c.key != "kb2");
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!(report.cards_removed, 2);
    assert_eq!(plan.cards_suspend, vec![kb1.clone()]);
    assert_eq!(plan.cards_delete, vec![kb2.clone()]);
    l.apply(&plan);
    let kept = l.cards.iter().find(|c| c.id == kb1).expect("reviewed card kept");
    assert!(kept.suspended);
    assert_eq!(kept.memory.reps, 3, "memory kept");
    assert!(!l.cards.iter().any(|c| c.id == kb2));
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert!(plan.is_empty());
    assert_eq!(report.cards_removed, 0, "counted once");
}

#[test]
fn removed_card_you_edited_is_kept() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    let kb2 = l.id_of("kb2", l.cards.iter().map(|c| c.id.clone())).expect("kb2");
    l.cards.iter_mut().find(|c| c.id == kb2).expect("card").hint = "my mnemonic".into();
    let mut b2 = b1.clone();
    b2.cards.retain(|c| c.key != "kb2");
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!((report.cards_removed, report.kept_local_edits), (0, 1));
    assert_eq!(plan.detach, vec![kb2]);
}

#[test]
fn prereqs_become_upstream_keeping_your_edges_and_skipping_loops() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    let (ua, ub, uc) = (l.unit_id("a"), l.unit_id("b"), l.unit_id("c"));
    // Imported: a → b → c. Yours: unit m with m → b and a → m.
    l.units.push(unit("m", "Mine", 2, NOW));
    l.prereqs.push(edge("m", &ub));
    l.prereqs.push(edge(&ua, "m"));

    // Upstream drops a → b, keeps b → c, adds c → a and a new unit d with d → a.
    let mut b2 = b1.clone();
    b2.units.push(SharedUnit { key: "d".into(), title: "Unit d".into(), ..b1.units[0].clone() });
    b2.prereqs = vec![
        SharedPrereq { from: "b".into(), to: "c".into() },
        SharedPrereq { from: "c".into(), to: "a".into() },
        SharedPrereq { from: "d".into(), to: "a".into() },
    ];
    // c → a would close a → m → b → c → a through your edges: skipped.
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!(plan.prereqs_remove, vec![edge(&ua, &ub)]);
    assert_eq!(report.prereqs_removed, 1);
    assert_eq!(
        plan.prereqs_add,
        vec![(UnitRef::New("d".into()), UnitRef::Local(ua.clone()))],
        "c → a would close a loop with your edges"
    );
    assert_eq!(report.prereqs_added, 1);
    l.apply(&plan);
    let ud = l.unit_id("d");
    let mut got: Vec<Prereq> = l.prereqs.clone();
    got.sort_by(|x, y| (&x.from, &x.to).cmp(&(&y.from, &y.to)));
    let mut want = vec![edge(&ub, &uc), edge("m", &ub), edge(&ua, "m"), edge(&ud, &ua)];
    want.sort_by(|x, y| (&x.from, &x.to).cmp(&(&y.from, &y.to)));
    assert_eq!(got, want, "your edges untouched, imported ones follow upstream");
}

#[test]
fn a_looping_upstream_never_creates_a_loop() {
    let mut b = export(&sharer().content(), &options(), 1, NOW);
    b.prereqs.push(SharedPrereq { from: "c".into(), to: "a".into() });
    let (plan, report) = plan_merge(&Local::empty().view(), &b);
    assert_eq!(report.prereqs_added, 2);
    let mut l = Local::empty();
    l.apply(&plan);
    assert!(acyclic(&l.prereqs));
}

#[test]
fn update_adds_new_quizzes_sources_chats_but_leaves_existing_alone() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let l = Local::imported(&b1);
    let mut b2 = b1.clone();
    b2.quizzes[0].title = "Renamed upstream".into();
    b2.sources.push(SharedSource {
        key: "notes".into(),
        name: "notes.md".into(),
        kind: SourceKind::Notes,
        bytes: 10,
        included: false,
        url: String::new(),
    });
    let mut chat = b2.chats[0].clone();
    chat.key = "chat2".into();
    b2.chats.push(chat);
    let (plan, report) = plan_merge(&l.view(), &b2);
    assert_eq!((report.quizzes_added, report.sources_added, report.chats_added), (0, 1, 1));
    assert_eq!(plan.sources_add[0].key, "notes");
    assert_eq!(plan.chats_add[0].key, "chat2");
}

#[test]
fn course_fields_are_yours_except_a_missing_exam_date() {
    let b1 = export(&sharer().content(), &options(), 1, NOW);
    let mut l = Local::imported(&b1);
    assert_eq!(l.course.exam_at, Some(NOW + 20 * DAY));
    l.course.exam_at = Some(NOW + 5 * DAY);
    let mut b2 = b1.clone();
    b2.course.exam_at = Some(NOW + 30 * DAY);
    b2.course.title = "Renamed".into();
    let (plan, _) = plan_merge(&l.view(), &b2);
    assert_eq!(plan.exam, None);
    l.course.exam_at = None;
    let (plan, _) = plan_merge(&l.view(), &b2);
    assert_eq!(plan.exam, Some((NOW + 30 * DAY, "Final exam".to_owned())));
}

#[test]
fn validation_rejects_damaged_bundles() {
    let good = export(&sharer().content(), &options(), 1, NOW);
    assert_eq!(validate(&good), Ok(()));
    let mut b = good.clone();
    b.manifest.format = "zip".into();
    assert!(validate(&b).unwrap_err().contains("isn't a CRAM course"));
    let mut b = good.clone();
    b.manifest.version = 2;
    assert_eq!(validate(&b), Ok(()), "format 2 (links) reads");
    b.manifest.version = 3;
    assert_eq!(validate(&b).unwrap_err(), NEWER);
    let mut b = good.clone();
    b.cards[0].unit_key = "nope".into();
    assert!(validate(&b).is_err());
    let mut b = good.clone();
    b.units[1].key = b.units[0].key.clone();
    assert!(validate(&b).unwrap_err().contains("share the key"));
    let mut b = good.clone();
    b.units[0].key = "../evil".into();
    assert!(validate(&b).unwrap_err().contains("unusable key"));
    let mut b = good.clone();
    b.prereqs.push(SharedPrereq { from: "a".into(), to: "zzz".into() });
    assert!(validate(&b).is_err());
    let mut b = good;
    b.course.settings.target_retention = 5.0;
    assert!(validate(&b).unwrap_err().contains("out of range"));
}
