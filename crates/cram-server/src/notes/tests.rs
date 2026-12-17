//! The notes writer against a stand-in omp (a shell script speaking just enough RPC to deliver `submit_notes` calls
//! from a file, in order across processes), the routes, what is stored per form, and the job's states.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use contract::*;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::agent::Agents;
use crate::app::{App, new_id};
use crate::db::Db;
use crate::share::Imports;
use crate::share_client::ShareClient;

/// An omp that answers every command, lists one model, and on each prompt (or each refused call) makes the next
/// `submit_notes` call in `calls.jsonl`, counting on from the last process (`n`). What it is sent goes to `in.jsonl`.
const STUB: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
call() {
  n=$(cat "$dir/n" 2>/dev/null || echo 0)
  n=$((n+1))
  echo "$n" > "$dir/n"
  args=$(sed -n "${n}p" "$dir/calls.jsonl")
  echo "{\"type\":\"host_tool_call\",\"id\":\"h$n\",\"toolCallId\":\"t$n\",\"toolName\":\"submit_notes\",\"arguments\":$args}"
}
echo "$@" >> "$dir/args.txt"
echo '{"type":"ready"}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/in.jsonl"
  case "$line" in
    *'"type":"host_tool_result"'*)
      case "$line" in
        *'"isError":true'*) call ;;
        *) echo '{"type":"prompt_result","id":"p1","status":"completed"}' ;;
      esac ;;
    *)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":"\(c[0-9]*\)".*/\1/p')
      case "$line" in
        *'"type":"get_available_models"'*) echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true,\"data\":{\"models\":[{\"provider\":\"stub\",\"id\":\"m\"}]}}" ;;
        *) echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true}" ;;
      esac
      case "$line" in *'"type":"prompt"'*) call ;; esac ;;
  esac
done
"#;

fn app(omp: Option<PathBuf>, data: PathBuf) -> Arc<App> {
    let (events, _) = broadcast::channel(256);
    Arc::new(App {
        db: Db::open(&data.join("cram.db")).expect("db"),
        events,
        data,
        agents: Agents::new(omp),
        shutdown: CancellationToken::new(),
        share: ShareClient::new("http://127.0.0.1:9"),
        imports: Imports::default(),
        fitting: Default::default(),
        auth: Default::default(),
        together: Default::default(),
    })
}

fn data(tag: &str) -> PathBuf {
    let data = std::env::temp_dir().join(format!("cram-notes-{tag}-{}", new_id()));
    std::fs::create_dir_all(data.join("courses")).expect("data dir");
    data
}

/// An app whose omp is the stub, delivering `calls` in order.
fn stubbed(tag: &str, calls: &[Value]) -> (Arc<App>, PathBuf) {
    let data = data(tag);
    let bin = data.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let omp = bin.join("omp");
    std::fs::write(&omp, STUB).expect("stub");
    std::fs::set_permissions(&omp, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let lines: Vec<String> = calls.iter().map(Value::to_string).collect();
    std::fs::write(bin.join("calls.jsonl"), lines.join("\n") + "\n").expect("calls");
    (app(Some(omp), data), bin)
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap_or_default()
}

const BOOK: &str = "SRCBOOK";

/// A course with Stewart as a source and one unit citing it; the unit.
async fn unit(app: &Arc<App>) -> Unit {
    let course = app
        .create_course(NewCourse {
            title: "MATH 151".into(),
            subject: "Calculus I".into(),
            exam_at: None,
            exam_label: String::new(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course");
    let source = Source {
        id: BOOK.into(),
        course_id: course.id.clone(),
        name: "Stewart.pdf".into(),
        kind: SourceKind::Textbook,
        path: "/books/stewart.pdf".into(),
        bytes: 10,
        added_at: 1,
        accepted: true,
        priority: false,
        note: String::new(),
    };
    app.db.call(move |c| db::insert_source(c, &source)).await.expect("source");
    app.create_unit(
        course.id.clone(),
        UnitInput {
            title: "Implicit differentiation".into(),
            summary: "Differentiate both sides, treating $y$ as a function of $x$.".into(),
            objectives: vec!["Find dy/dx for an implicitly defined curve".into(), "Find the tangent line at a point".into()],
            est_minutes: 35,
            weight: 2,
            module: "Derivatives".into(),
            source_refs: vec![SourceRef { source_id: BOOK.into(), locator: "Stewart §3.5, pp. 208–215".into() }],
        },
    )
    .await
    .expect("unit")
}

fn notes(body: &str) -> Value {
    json!({ "body": body })
}

const DETAILED: &str = "## Method\n\nDifferentiate both sides [Stewart p. 208](source:SRCBOOK?page=240).\n\n:::example \
                        Find $y'$ for $x^2 + y^2 = 25$.\n1. $2x + 2yy' = 0$.\n2. $y' = -x/y$.\n:::";
const SUMMARY: &str = "Differentiate both sides; solve for $y'$ [p. 208](source:SRCBOOK?page=240).";

async fn notes_of(app: &Arc<App>, unit_id: &str) -> Vec<UnitNote> {
    get(app, unit_id.to_owned()).await.expect("notes")
}

fn form(list: &[UnitNote], form: NotesForm) -> UnitNote {
    list.iter().find(|n| n.form == form).cloned().expect("every form is listed")
}

/// Waits until `form` of the unit's notes is no longer being written.
async fn settled(app: &Arc<App>, unit_id: &str, f: NotesForm) -> UnitNote {
    for _ in 0..200 {
        let n = form(&notes_of(app, unit_id).await, f);
        if n.status != NoteStatus::Writing {
            return n;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the {f:?} notes were still being written after 10 s");
}

#[test]
fn the_writer_is_told_the_objectives_the_cited_pages_and_the_form() {
    let u = Unit {
        id: "u1".into(),
        course_id: "c".into(),
        title: "Implicit differentiation".into(),
        summary: "Both sides.".into(),
        objectives: vec!["Find dy/dx implicitly".into(), "Find a tangent line".into()],
        est_minutes: 35,
        weight: 2,
        source_refs: vec![SourceRef { source_id: BOOK.into(), locator: "Stewart §3.5, pp. 208–215".into() }],
        module: String::new(),
        pos: None,
        tested_out: false,
        mastered_at: None,
        started_at: None,
        prior: None,
        flag: None,
        struggling: false,
        created_at: 0,
    };
    let book = Source {
        id: BOOK.into(),
        course_id: "c".into(),
        name: "Stewart.pdf".into(),
        kind: SourceKind::Textbook,
        path: "/books/stewart.pdf".into(),
        bytes: 1,
        added_at: 0,
        accepted: true,
        priority: false,
        note: String::new(),
    };
    let detailed = message(&u, std::slice::from_ref(&book), NotesForm::Detailed, None);
    for want in ["Implicit differentiation", "Find dy/dx implicitly", "Find a tangent line", "Stewart §3.5, pp. 208–215"] {
        assert!(detailed.contains(want), "{want} is in: {detailed}");
    }
    assert!(detailed.contains(BOOK) && detailed.contains("/books/stewart.pdf"), "the source's id and file: {detailed}");
    assert!(detailed.contains("Detailed"), "{detailed}");
    let summary = message(&u, &[book.clone()], NotesForm::Summary, None);
    assert!(summary.contains("Summary") && !summary.contains("Detailed notes"), "{summary}");
    // the interactive and summary writers start from the detailed notes when there are some
    let interactive = message(&u, &[book], NotesForm::Interactive, Some("THE DETAILED BODY"));
    assert!(interactive.contains("Interactive") && interactive.contains("THE DETAILED BODY"), "{interactive}");
}

#[tokio::test]
async fn notes_are_written_on_demand_and_stored_per_form() {
    let (app, bin) = stubbed(
        "forms",
        &[
            // no citation: back to be fixed
            notes("Differentiate both sides."),
            notes(DETAILED),
            notes(SUMMARY),
        ],
    );
    let u = unit(&app).await;
    let before = notes_of(&app, &u.id).await;
    assert_eq!(before.iter().map(|n| n.form).collect::<Vec<_>>(), NotesForm::ALL, "all three, in order");
    assert!(before.iter().all(|n| n.status == NoteStatus::Missing && n.body.is_empty()), "nothing written: {before:?}");

    let (base, client) = crate::guard::tests::serve(&app).await;
    let client = client.build().expect("client");
    let res = client
        .post(format!("{base}/api/units/{}/notes", u.id))
        .json(&json!({ "form": "detailed" }))
        .send()
        .await
        .expect("sent");
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let started: UnitNote = res.json().await.expect("a note");
    assert_eq!((started.form, started.status), (NotesForm::Detailed, NoteStatus::Writing));

    let detailed = settled(&app, &u.id, NotesForm::Detailed).await;
    assert_eq!(detailed.status, NoteStatus::Ready, "{detailed:?}");
    assert_eq!(detailed.body, DETAILED);
    assert!(detailed.updated_at.is_some() && detailed.error.is_empty());
    let sent = read(&bin, "in.jsonl");
    assert!(sent.contains(r#""name":"submit_notes""#), "the tool is set: {sent}");
    assert!(sent.contains("Find dy/dx for an implicitly defined curve"), "the objectives go to omp: {sent}");
    assert!(sent.contains("cite no source"), "the uncited notes went back: {sent}");

    // the summary is its own row: writing it leaves the detailed notes as they were
    let summary = write(&app, &u.id, NotesForm::Summary).await.expect("started");
    assert_eq!(summary.status, NoteStatus::Writing);
    assert_eq!(settled(&app, &u.id, NotesForm::Summary).await.body, SUMMARY);
    let listed: Vec<UnitNote> = client
        .get(format!("{base}/api/units/{}/notes", u.id))
        .send()
        .await
        .expect("sent")
        .json()
        .await
        .expect("notes");
    assert_eq!(form(&listed, NotesForm::Detailed).body, DETAILED, "one form doesn't overwrite another");
    assert_eq!(form(&listed, NotesForm::Summary).body, SUMMARY);
    assert_eq!(form(&listed, NotesForm::Interactive).status, NoteStatus::Missing);
    // the summary writer worked from the detailed notes
    assert!(read(&bin, "in.jsonl").contains("y' = -x/y"), "the detailed notes went to the summary writer");
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test]
async fn a_failed_rewrite_says_why_and_keeps_the_notes_before_it() {
    let bad = notes("No citations at all.");
    let (app, _bin) = stubbed("fail", &[notes(SUMMARY), bad.clone(), bad.clone(), bad]);
    let u = unit(&app).await;
    write(&app, &u.id, NotesForm::Summary).await.expect("started");
    assert_eq!(settled(&app, &u.id, NotesForm::Summary).await.status, NoteStatus::Ready);

    write(&app, &u.id, NotesForm::Summary).await.expect("rewrite started");
    let failed = settled(&app, &u.id, NotesForm::Summary).await;
    assert_eq!(failed.status, NoteStatus::Failed, "{failed:?}");
    assert!(failed.error.contains("cite no source"), "the reason is plain: {}", failed.error);
    assert_eq!(failed.body, SUMMARY, "the notes from before stay");
    assert!(!failed.progress.is_empty(), "what it did stays readable");
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test]
async fn a_write_cut_off_by_a_restart_reads_as_failed() {
    let app = app(None, data("restart"));
    let u = unit(&app).await;
    let id = u.id.clone();
    app.db
        .call(move |c| db::set_note_writing(c, &id, NotesForm::Interactive))
        .await
        .expect("a row left writing");
    let n = form(&notes_of(&app, &u.id).await, NotesForm::Interactive);
    assert_eq!(n.status, NoteStatus::Failed);
    assert!(n.error.contains("restarted"), "{}", n.error);
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test]
async fn without_omp_or_the_unit_nothing_is_written() {
    let app = app(None, data("off"));
    let u = unit(&app).await;
    let e = write(&app, &u.id, NotesForm::Detailed).await.unwrap_err();
    assert_eq!(e.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert!(e.message.contains("omp"), "{}", e.message);
    assert_eq!(form(&notes_of(&app, &u.id).await, NotesForm::Detailed).status, NoteStatus::Missing, "nothing started");
    assert_eq!(write(&app, "nope", NotesForm::Detailed).await.unwrap_err().status, axum::http::StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "nope".into()).await.unwrap_err().status, axum::http::StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(&app.data).ok();
}
