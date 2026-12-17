//! Sharing (docs/sharing.md): export to a `.cram` file, publish to the share service, import previews, and
//! updates merged into an imported course. What an update changes is decided by `cram_core::share::plan_merge`;
//! this module applies it in one transaction.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use contract::*;
use cram_core::fsrs;
use cram_core::share::{self, Bundle, CourseContent, LocalCourse, MergePlan, Origins, SharedCard, SharedUnit, UnitRef};
use rusqlite::Connection;

use crate::app::{App, Snapshot, new_id, now_ms};
use crate::bundle::{self, PackFile, Unpacked};
use crate::db::{self, ChatRow, Published, Shared};
use crate::error::{ApiErr, ApiResult};
use crate::links;

/// How long an import preview can be confirmed.
const PREVIEW_TTL: Duration = Duration::from_secs(60 * 60);

/// An import waiting for `POST /import/:token`: the `.cram` on disk (source files are extracted from it) and its
/// parsed entries.
#[derive(Clone)]
struct Pending {
    path: PathBuf,
    unpacked: Arc<Unpacked>,
    /// Empty for a file.
    share_id: String,
    url: String,
    expires: Instant,
}

/// Import previews by token.
#[derive(Default)]
pub struct Imports(Mutex<HashMap<String, Pending>>);

impl Imports {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Drops expired previews and their files.
    fn purge(&self) {
        let now = Instant::now();
        let expired: Vec<Pending> = {
            let mut map = self.lock();
            let keys: Vec<String> = map.iter().filter(|(_, p)| p.expires <= now).map(|(k, _)| k.clone()).collect();
            keys.iter().filter_map(|k| map.remove(k)).collect()
        };
        for p in expired {
            let _ = std::fs::remove_file(&p.path);
        }
    }
}

/// Where an import link points.
#[derive(Debug, PartialEq)]
enum Target {
    Share { base: String, id: String },
    File(String),
}

fn share_id_like(s: &str) -> bool {
    (4..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// A share page URL (`<service>/s/<id>`), a bare share id, a bundle URL of the service, or a direct `.cram` URL.
fn parse_target(input: &str, default_base: &str) -> ApiResult<Target> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ApiErr::bad("Paste a share link, or a link to a .cram file."));
    }
    if !input.contains("://") {
        return if share_id_like(input) {
            Ok(Target::Share { base: default_base.trim_end_matches('/').to_owned(), id: input.to_ascii_lowercase() })
        } else {
            Err(ApiErr::bad("That doesn't look like a share link. Copy the whole link and try again."))
        };
    }
    if !(input.starts_with("https://") || input.starts_with("http://")) {
        return Err(ApiErr::bad("Share links start with https://."));
    }
    let path_end = input.find(['?', '#']).unwrap_or(input.len());
    let without_query = &input[..path_end];
    let id_after = |marker: &str| -> Option<(String, String)> {
        let i = without_query.find(marker)?;
        let id = without_query[i + marker.len()..].split('/').next()?;
        share_id_like(id).then(|| (without_query[..i].to_owned(), id.to_ascii_lowercase()))
    };
    if let Some((base, id)) = id_after("/s/") {
        return Ok(Target::Share { base, id });
    }
    if without_query.ends_with("/bundle")
        && let Some((base, id)) = id_after("/v1/shares/")
    {
        return Ok(Target::Share { base, id });
    }
    Ok(Target::File(input.to_owned()))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiErr::internal(format!("Background task failed: {e}")))?
}

fn key_of(origins: &Origins, id: &str) -> String {
    origins.get(id).map_or_else(|| id.to_owned(), |o| o.key.clone())
}

/// The bundle for `options` from the stored course, and the source files to pack (included sources whose file
/// is missing here are shared by name only).
fn load_content(
    c: &Connection,
    course: &Course,
    options: &ShareOptions,
    revision: u32,
    now: Ms,
) -> ApiResult<(Bundle, Vec<PackFile>)> {
    let id = &course.id;
    let units = db::units(c, id)?;
    let prereqs = db::prereqs(c, id)?;
    let cards = db::cards(c, id)?;
    // A Prove it quiz is priming progress: never shared.
    let quizzes = if options.include_quizzes { db::shareable_quizzes(c, id)? } else { Vec::new() };
    let sources = db::sources(c, id)?;
    let chats = if options.include_chats {
        let mut out = Vec::new();
        for r in db::chats(c, id)? {
            let messages = db::messages(c, &r.chat.id)?;
            out.push((r.chat, messages));
        }
        out
    } else {
        Vec::new()
    };
    let origins = db::origins(c, id)?;
    let content = CourseContent {
        course,
        units: &units,
        prereqs: &prereqs,
        cards: &cards,
        quizzes: &quizzes,
        sources: &sources,
        chats: &chats,
        origins: &origins,
    };
    let mut bundle = share::export(&content, options, revision, now);
    let mut files = Vec::new();
    for s in bundle.sources.iter_mut().filter(|s| s.included) {
        let local = sources.iter().find(|x| key_of(&origins, &x.id) == s.key);
        match local.filter(|x| !x.path.is_empty() && Path::new(&x.path).is_file()) {
            Some(x) => files.push(PackFile { key: s.key.clone(), name: s.name.clone(), path: PathBuf::from(&x.path) }),
            None => s.included = false,
        }
    }
    Ok((bundle, files))
}

/// The course as it leaves the server: `share.stale` computed (content now vs. the last published revision).
pub fn course_out(c: &Connection, mut course: Course) -> ApiResult<Course> {
    let Some(options) = course.share.as_ref().map(|s| s.options.clone()) else { return Ok(course) };
    let published = db::share_secret(c, &course.id)?.map(|(_, hash)| hash);
    let (bundle, _) = load_content(c, &course, &options, 0, 0)?;
    let stale = published.as_deref() != Some(share::content_hash(&bundle).as_str());
    if let Some(s) = course.share.as_mut() {
        s.stale = stale;
    }
    Ok(course)
}

fn plan_in(c: &Connection, course_id: &str, incoming: &Bundle) -> ApiResult<(MergePlan, MergeReport)> {
    let s = Snapshot::load(c, course_id)?;
    let sources = db::sources(c, course_id)?;
    let chats: Vec<Chat> = db::chats(c, course_id)?.into_iter().map(|r| r.chat).collect();
    let origins = db::origins(c, course_id)?;
    let local = LocalCourse {
        course: &s.course,
        units: &s.units,
        prereqs: &s.prereqs,
        cards: &s.cards,
        quizzes: &s.quizzes,
        sources: &sources,
        chats: &chats,
        checkpoints: &s.checkpoints,
        origins: &origins,
    };
    Ok(share::plan_merge(&local, incoming))
}

fn nothing_to_share() -> ApiErr {
    ApiErr::bad("There's nothing to share yet: pick at least one unit, or build the map first.")
}

impl App {
    pub fn imports_dir(&self) -> PathBuf {
        self.data.join("imports")
    }

    // ───────────────────────────── export and publish ─────────────────────────────

    /// The `.cram` file for `options`: (course title, bytes).
    pub async fn export_file(&self, course_id: String, options: ShareOptions) -> ApiResult<(String, Vec<u8>)> {
        let (title, bundle, files) = self
            .db
            .call(move |c| {
                let course = db::course(c, &course_id)?;
                let (bundle, files) = load_content(c, &course, &options, 1, now_ms())?;
                Ok((course.title, bundle, files))
            })
            .await?;
        if bundle.units.is_empty() {
            return Err(nothing_to_share());
        }
        let bytes = blocking(move || bundle::write(&bundle, &files)).await?;
        Ok((title, bytes))
    }

    /// Publishes the course: a new share the first time, else a new revision of it.
    pub async fn publish(&self, course_id: String, options: ShareOptions) -> ApiResult<PublishResult> {
        let now = now_ms();
        let opts = options.clone();
        let (course, secret, bundle, files) = self
            .db
            .call(move |c| {
                let course = db::course(c, &course_id)?;
                let secret = db::share_secret(c, &course_id)?;
                let revision = course.share.as_ref().map_or(1, |s| s.revision + 1);
                let (bundle, files) = load_content(c, &course, &opts, revision, now)?;
                Ok((course, secret, bundle, files))
            })
            .await?;
        if bundle.units.is_empty() {
            return Err(nothing_to_share());
        }
        let hash = share::content_hash(&bundle);
        let bytes = blocking(move || bundle::write(&bundle, &files)).await?;
        let (info, token) = match (&course.share, secret) {
            (Some(s), Some((token, _))) => {
                let base = self.share.base_of(&s.url);
                let up = self.share.update(&base, &s.share_id, &token, bytes).await?;
                let info = ShareInfo {
                    share_id: s.share_id.clone(),
                    url: up.url,
                    revision: up.revision,
                    published_at: now,
                    options,
                    stale: false,
                };
                (info, token)
            }
            _ => {
                let made = self.share.create(bytes).await?;
                let info = ShareInfo {
                    share_id: made.id,
                    url: made.url,
                    revision: made.revision,
                    published_at: now,
                    options,
                    stale: false,
                };
                (info, made.edit_token)
            }
        };
        let published = Published { info: info.clone(), token, hash };
        let id = course.id.clone();
        self.db.call(move |c| db::set_course_share(c, &id, Some(&published))).await?;
        // A visible course shows on the profile once published (and its unit count follows each revision), in the
        // background: publishing never waits on the account service.
        if course.visibility != Visibility::Private {
            self.queue_listing(&course.id, db::ListingAction::Put).await?;
        }
        self.emit(Event::CourseChanged { course_id: course.id });
        Ok(PublishResult { share: info })
    }

    /// Deletes the share on the service and forgets it here. A course on the profile comes off it first; if that
    /// can't be done, nothing changes and the error says why.
    pub async fn unpublish(&self, course_id: String) -> ApiResult<()> {
        let id = course_id.clone();
        let (course, secret) = self.db.call(move |c| Ok((db::course(c, &id)?, db::share_secret(c, &id)?))).await?;
        self.unlist_first(&course).await?;
        if let (Some(s), Some((token, _))) = (&course.share, secret) {
            self.share.delete(&self.share.base_of(&s.url), &s.share_id, &token).await?;
        }
        let id = course_id.clone();
        self.db.call(move |c| db::set_course_share(c, &id, None)).await?;
        self.emit(Event::CourseChanged { course_id });
        Ok(())
    }

    // ───────────────────────────── import ─────────────────────────────

    /// Reads a `.cram` (from a file or a link) and keeps it for an hour behind a token.
    async fn preview(&self, bytes: Vec<u8>, share_id: String, url: String) -> ApiResult<ImportPreview> {
        self.imports.purge();
        let size = bytes.len() as u64;
        let (unpacked, bytes) = blocking(move || Ok((bundle::read(&bytes)?, bytes))).await?;
        let token = new_id();
        let dir = self.imports_dir();
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("{token}.cram"));
        tokio::fs::write(&path, &bytes).await?;
        let existing = if share_id.is_empty() {
            None
        } else {
            let sid = share_id.clone();
            self.db.call(move |c| db::course_by_share(c, &sid)).await?.map(|c| c.id)
        };
        let b = &unpacked.bundle;
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let preview = ImportPreview {
            token: token.clone(),
            title: b.course.title.clone(),
            subject: b.course.subject.clone(),
            author: b.manifest.author.clone(),
            note: b.manifest.note.clone(),
            exam_label: b.course.exam_label.clone(),
            exam_at: b.course.exam_at,
            units: count(b.units.len()),
            modules: b.manifest.modules.clone(),
            cards: count(b.cards.len()),
            quizzes: count(b.quizzes.len()),
            sources: count(b.sources.iter().filter(|s| s.kind != SourceKind::Link).count()),
            // The sharer opted in and at least one file is actually inside.
            sources_included: b.manifest.includes.sources && !unpacked.files.is_empty(),
            chats: count(b.chats.len()),
            revision: b.manifest.revision,
            bytes: size,
            existing_course_id: existing,
            links: b
                .sources
                .iter()
                .filter(|s| s.kind == SourceKind::Link)
                .filter_map(|s| {
                    let url = links::check(&s.url).ok()?;
                    Some(PreviewLink { name: s.name.clone(), host: links::host(&url), url: url.to_string() })
                })
                .collect(),
            links_left_out: unpacked.links_left_out,
        };
        let pending =
            Pending { path, unpacked: Arc::new(unpacked), share_id, url, expires: Instant::now() + PREVIEW_TTL };
        self.imports.lock().insert(token, pending);
        Ok(preview)
    }

    pub async fn preview_file(&self, bytes: Vec<u8>) -> ApiResult<ImportPreview> {
        self.preview(bytes, String::new(), String::new()).await
    }

    pub async fn preview_url(&self, input: ImportFromUrl) -> ApiResult<ImportPreview> {
        match parse_target(&input.url, self.share.base())? {
            Target::Share { base, id } => {
                let (bytes, _) = self.share.bundle(&base, &id, None).await?;
                let page = format!("{base}/s/{id}");
                self.preview(bytes, id, page).await
            }
            Target::File(url) => {
                let bytes = self.share.download(&url).await?;
                self.preview(bytes, String::new(), String::new()).await
            }
        }
    }

    /// Imports a previewed course: a new course, or an update of the course already imported from that share. Its
    /// links are allowed for agents only when `choice.accept_links`. The preview is claimed for the duration, so a
    /// double submit can't import twice; it stays usable on failure.
    pub async fn import(&self, token: String, choice: ImportChoice) -> ApiResult<Course> {
        self.imports.purge();
        let pending = self.imports.lock().remove(&token).ok_or_else(|| {
            ApiErr::new(StatusCode::NOT_FOUND, "This import has expired. Open the file or link again.")
        })?;
        match self.import_pending(&pending, choice.accept_links).await {
            Ok(course) => {
                let _ = tokio::fs::remove_file(&pending.path).await;
                Ok(course)
            }
            Err(e) => {
                self.imports.lock().insert(token, pending);
                Err(e)
            }
        }
    }

    async fn import_pending(&self, pending: &Pending, accept_links: bool) -> ApiResult<Course> {
        let now = now_ms();
        let manifest = &pending.unpacked.bundle.manifest;
        let existing = if pending.share_id.is_empty() {
            None
        } else {
            let sid = pending.share_id.clone();
            self.db.call(move |c| db::course_by_share(c, &sid)).await?
        };
        let origin = CourseOrigin {
            share_id: pending.share_id.clone(),
            url: pending.url.clone(),
            author: manifest.author.clone(),
            revision: manifest.revision,
            imported_at: existing.as_ref().and_then(|c| c.origin.as_ref()).map_or(now, |o| o.imported_at),
        };
        let course = match existing {
            Some(course) => {
                self.merge_into(&course.id, &pending.path, &pending.unpacked, origin, accept_links).await?.0
            }
            None => {
                let shared = &pending.unpacked.bundle.course;
                let course = Course {
                    id: new_id(),
                    title: shared.title.trim().to_owned(),
                    subject: shared.subject.clone(),
                    exam_at: shared.exam_at,
                    exam_label: if shared.exam_label.trim().is_empty() {
                        "Final exam".to_owned()
                    } else {
                        shared.exam_label.clone()
                    },
                    settings: shared.settings.clone().into_settings(String::new()),
                    created_at: now,
                    origin: Some(origin.clone()),
                    share: None,
                    priming: PrimingStatus::NotStarted,
                    visibility: Visibility::Private,
                    quick: false,
                };
                for dir in [self.sources_dir(&course.id), self.chats_dir(&course.id), self.prompts_dir(&course.id)] {
                    tokio::fs::create_dir_all(dir).await?;
                }
                let row = course.clone();
                self.db.call(move |c| db::insert_course(c, &row)).await?;
                match self.merge_into(&course.id, &pending.path, &pending.unpacked, origin, accept_links).await {
                    Ok((course, _)) => course,
                    Err(e) => {
                        let id = course.id.clone();
                        let _ = self.db.call(move |c| db::delete_course(c, &id)).await;
                        let _ = tokio::fs::remove_dir_all(self.course_dir(&course.id)).await;
                        return Err(e);
                    }
                }
            }
        };
        let id = course.id.clone();
        self.db.call(move |c| course_out(c, db::course(c, &id)?)).await
    }

    // ───────────────────────────── updates ─────────────────────────────

    fn share_origin(course: &Course) -> ApiResult<CourseOrigin> {
        match &course.origin {
            Some(o) if !o.share_id.is_empty() => Ok(o.clone()),
            Some(_) => Err(ApiErr::bad("This course was imported from a file, so it has no link to update from.")),
            None => Err(ApiErr::bad("This course wasn't imported from a share link, so it has no updates.")),
        }
    }

    /// Asks the origin share for a newer revision and dry-runs the merge.
    pub async fn check_update(&self, course_id: String) -> ApiResult<UpdateCheck> {
        let cid = course_id.clone();
        let course = self.db.call(move |c| db::course(c, &cid)).await?;
        let origin = Self::share_origin(&course)?;
        let current = origin.revision;
        let failed =
            |e: ApiErr| UpdateCheck { available: false, current, latest: current, changes: None, error: e.message };
        let base = self.share.base_of(&origin.url);
        let meta = match self.share.meta(&base, &origin.share_id).await {
            Ok(m) => m,
            Err(e) => return Ok(failed(e)),
        };
        if meta.revision <= current {
            return Ok(UpdateCheck {
                available: false,
                current,
                latest: meta.revision,
                changes: None,
                error: String::new(),
            });
        }
        let unpacked = match self.share.bundle(&base, &origin.share_id, Some(meta.revision)).await {
            Ok((bytes, _)) => match blocking(move || bundle::read(&bytes)).await {
                Ok(u) => u,
                Err(e) => return Ok(failed(e)),
            },
            Err(e) => return Ok(failed(e)),
        };
        let (_, report) = self.db.call(move |c| plan_in(c, &course_id, &unpacked.bundle)).await?;
        Ok(UpdateCheck { available: true, current, latest: meta.revision, changes: Some(report), error: String::new() })
    }

    /// Downloads the latest revision of the origin share and merges it.
    pub async fn apply_update(&self, course_id: String) -> ApiResult<MergeReport> {
        let cid = course_id.clone();
        let course = self.db.call(move |c| db::course(c, &cid)).await?;
        let origin = Self::share_origin(&course)?;
        let base = self.share.base_of(&origin.url);
        let (bytes, served) = self.share.bundle(&base, &origin.share_id, None).await?;
        let dir = self.imports_dir();
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("{}.cram", new_id()));
        tokio::fs::write(&path, &bytes).await?;
        let result = async {
            let unpacked = blocking(move || bundle::read(&bytes)).await?;
            let revision = served.unwrap_or(unpacked.bundle.manifest.revision);
            if revision <= origin.revision {
                return Ok(MergeReport::default());
            }
            let next = CourseOrigin { revision, author: unpacked.bundle.manifest.author.clone(), ..origin.clone() };
            // Links new in an update wait for the learner to allow them on the Sources page.
            Ok(self.merge_into(&course_id, &path, &unpacked, next, false).await?.1)
        }
        .await;
        let _ = tokio::fs::remove_file(&path).await;
        result
    }

    /// Plans and applies `unpacked` onto the course (source files extracted from `cram`; new links allowed for agents
    /// only with `accept_links`), records `origin`, and emits the change events.
    async fn merge_into(
        &self,
        course_id: &str,
        cram: &Path,
        unpacked: &Unpacked,
        origin: CourseOrigin,
        accept_links: bool,
    ) -> ApiResult<(Course, MergeReport)> {
        let incoming = Arc::new(unpacked.bundle.clone());
        // Which source files are new here: extract those before the transaction.
        let (cid, b) = (course_id.to_owned(), Arc::clone(&incoming));
        let new_keys: HashSet<String> = self
            .db
            .call(move |c| {
                let (plan, _) = plan_in(c, &cid, &b)?;
                Ok(plan.sources_add.into_iter().filter(|s| s.included).map(|s| s.key).collect())
            })
            .await?;
        let wanted: HashMap<String, String> =
            unpacked.files.iter().filter(|(k, _)| new_keys.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let (cram, dir) = (cram.to_owned(), self.sources_dir(course_id));
        let files = Arc::new(blocking(move || bundle::extract_sources(&cram, &wanted, &dir)).await?);

        let (cid, b, f) = (course_id.to_owned(), Arc::clone(&incoming), Arc::clone(&files));
        let applied = self
            .db
            .call(move |c| {
                let (plan, report) = plan_in(c, &cid, &b)?;
                let tx = c.transaction()?;
                let quizzes = apply(&tx, &cid, &plan, &f, now_ms(), accept_links)?;
                db::set_course_origin(&tx, &cid, &origin)?;
                tx.commit()?;
                let used: HashSet<String> = plan.sources_add.into_iter().map(|s| s.key).collect();
                Ok((db::course(c, &cid)?, report, quizzes, used))
            })
            .await;
        let (course, report, quizzes, used) = match applied {
            Ok(x) => x,
            Err(e) => {
                for (path, _) in files.values() {
                    let _ = tokio::fs::remove_file(path).await;
                }
                return Err(e);
            }
        };
        // Extracted for a source that turned out to exist already (a concurrent import): not needed.
        for (key, (path, _)) in files.iter() {
            if !used.contains(key) {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
        self.graph_changed(course_id);
        self.cards_changed(course_id, None);
        for quiz_id in quizzes {
            self.emit(Event::QuizChanged { course_id: course_id.to_owned(), quiz_id });
        }
        self.emit(Event::CourseChanged { course_id: course_id.to_owned() });
        Ok((course, report))
    }
}

/// Applies a merge plan inside a transaction. `files`: extracted source files, key → (path, bytes). Answers the
/// ids of the quizzes added.
fn apply(
    tx: &Connection,
    course_id: &str,
    plan: &MergePlan,
    files: &HashMap<String, (String, u64)>,
    now: Ms,
    accept_links: bool,
) -> ApiResult<Vec<Id>> {
    let origins = db::origins(tx, course_id)?;
    let by_key = |ids: Vec<Id>| -> HashMap<String, Id> {
        ids.into_iter().filter_map(|id| origins.get(&id).map(|o| (o.key.clone(), id))).collect()
    };
    let mut source_ids = by_key(db::sources(tx, course_id)?.into_iter().map(|s| s.id).collect());
    let mut unit_ids = by_key(db::units(tx, course_id)?.into_iter().map(|u| u.id).collect());
    let mut chat_ids = by_key(db::chats(tx, course_id)?.into_iter().map(|r| r.chat.id).collect());

    for s in &plan.sources_add {
        let id = new_id();
        let (path, bytes) = if s.kind == SourceKind::Link {
            // Read bundles hold only checked links; checked again, as everything stored is.
            let Ok(url) = links::check(&s.url) else { continue };
            (url.to_string(), 0)
        } else {
            files.get(&s.key).cloned().unwrap_or((String::new(), s.bytes))
        };
        let source = Source {
            id: id.clone(),
            course_id: course_id.to_owned(),
            name: s.name.clone(),
            kind: s.kind,
            path,
            bytes,
            added_at: now,
            accepted: s.kind != SourceKind::Link || accept_links,
            // the learner's own marks stay on the sharer's computer
            priority: false,
            note: String::new(),
        };
        db::insert_source(tx, &source)?;
        db::set_origin(tx, Shared::Sources, &id, Some((&s.key, &share::source_hash(s))))?;
        source_ids.insert(s.key.clone(), id);
    }
    for id in &plan.units_delete {
        let u = db::unit(tx, id)?;
        db::delete_unit(tx, &u)?;
    }
    for id in &plan.detach {
        db::set_origin(tx, Shared::Units, id, None)?;
        db::set_origin(tx, Shared::Cards, id, None)?;
    }
    let refs = |u: &SharedUnit, source_ids: &HashMap<String, Id>| -> Vec<SourceRef> {
        u.source_refs
            .iter()
            .filter_map(|r| {
                source_ids.get(&r.source_key).map(|id| SourceRef { source_id: id.clone(), locator: r.locator.clone() })
            })
            .collect()
    };
    for u in &plan.units_add {
        let id = new_id();
        let unit = Unit {
            id: id.clone(),
            course_id: course_id.to_owned(),
            title: u.title.clone(),
            summary: u.summary.clone(),
            objectives: u.objectives.clone(),
            est_minutes: u.est_minutes,
            weight: u.weight,
            source_refs: refs(u, &source_ids),
            module: u.module.clone(),
            pos: None,
            tested_out: false,
            mastered_at: None,
            started_at: None,
            prior: None,
            flag: None,
            struggling: false,
            level: 1,
            created_at: now,
        };
        db::insert_unit(tx, &unit)?;
        db::set_origin(tx, Shared::Units, &id, Some((&u.key, &share::unit_hash(u))))?;
        unit_ids.insert(u.key.clone(), id);
    }
    for (id, u) in &plan.units_update {
        let mut x = db::unit(tx, id)?;
        x.title = u.title.clone();
        x.summary = u.summary.clone();
        x.objectives = u.objectives.clone();
        x.est_minutes = u.est_minutes;
        x.weight = u.weight;
        x.module = u.module.clone();
        x.source_refs = refs(u, &source_ids);
        db::update_unit(tx, &x)?;
        db::set_origin(tx, Shared::Units, id, Some((&u.key, &share::unit_hash(u))))?;
    }
    for (id, hash) in &plan.rehash {
        if let Some(o) = origins.get(id) {
            db::set_origin(tx, Shared::Units, id, Some((&o.key, hash)))?;
            db::set_origin(tx, Shared::Cards, id, Some((&o.key, hash)))?;
        }
    }
    let resolve = |r: &UnitRef| -> ApiResult<Id> {
        match r {
            UnitRef::Local(id) => Ok(id.clone()),
            UnitRef::New(key) => {
                unit_ids.get(key).cloned().ok_or_else(|| ApiErr::internal(format!("The update lost unit {key}.")))
            }
        }
    };
    for p in &plan.prereqs_remove {
        db::delete_prereq(tx, p)?;
    }
    for (from, to) in &plan.prereqs_add {
        db::insert_prereq(tx, course_id, &Prereq { from: resolve(from)?, to: resolve(to)? })?;
    }
    for id in &plan.cards_delete {
        db::delete_card(tx, id)?;
    }
    for id in &plan.cards_suspend {
        let mut x = db::card(tx, id)?;
        x.suspended = true;
        db::update_card(tx, &x)?;
    }
    // A passage in a source that didn't come along has nothing to point at.
    let provenance = |k: &SharedCard| -> Option<Provenance> {
        let p = k.provenance.as_ref()?;
        Some(Provenance {
            source_id: source_ids.get(&p.source_key)?.clone(),
            page: p.page.filter(|&n| n > 0),
            quote: p.quote.chars().take(crate::ops::QUOTE_MAX).collect(),
        })
    };
    for (unit, k) in &plan.cards_add {
        let id = new_id();
        let card = Card {
            id: id.clone(),
            unit_id: resolve(unit)?,
            kind: k.kind,
            front: k.front.clone(),
            back: k.back.clone(),
            explanation: k.explanation.clone(),
            hint: k.hint.clone(),
            source_locator: k.source_locator.clone(),
            provenance: provenance(k),
            memory: fsrs::new_memory(now),
            suspended: k.suspended,
            leech: false,
            origin: Origin::Agent,
            created_at: now,
        };
        db::insert_card(tx, course_id, &card)?;
        db::set_origin(tx, Shared::Cards, &id, Some((&k.key, &share::card_hash(k))))?;
    }
    for (id, k) in &plan.cards_update {
        let mut x = db::card(tx, id)?;
        x.kind = k.kind;
        x.front = k.front.clone();
        x.back = k.back.clone();
        x.explanation = k.explanation.clone();
        x.hint = k.hint.clone();
        x.source_locator = k.source_locator.clone();
        x.provenance = provenance(k);
        db::update_card(tx, &x)?;
        db::set_origin(tx, Shared::Cards, id, Some((&k.key, &share::card_hash(k))))?;
    }
    let mut quizzes = Vec::new();
    for q in &plan.quizzes_add {
        let id = new_id();
        let c = &q.config;
        let quiz = Quiz {
            id: id.clone(),
            course_id: course_id.to_owned(),
            title: q.title.clone(),
            config: QuizConfig {
                kind: c.kind,
                unit_ids: c.unit_keys.iter().filter_map(|k| unit_ids.get(k).cloned()).collect(),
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
            questions: q
                .questions
                .iter()
                .filter_map(|x| {
                    Some(Question {
                        id: x.id.clone(),
                        unit_id: unit_ids.get(&x.unit_key)?.clone(),
                        kind: x.kind,
                        prompt: x.prompt.clone(),
                        choices: x.choices.clone(),
                        answer: x.answer.clone(),
                        tolerance: x.tolerance,
                        explanation: x.explanation.clone(),
                        objective: x.objective.clone(),
                        difficulty: x.difficulty,
                    })
                })
                .collect(),
            answers: Vec::new(),
            score: None,
            passed: None,
            created_at: now,
            started_at: None,
            finished_at: None,
            error: String::new(),
        };
        db::insert_quiz(tx, &quiz)?;
        db::set_origin(tx, Shared::Quizzes, &id, Some((&q.key, &share::quiz_hash(q))))?;
        quizzes.push(id);
    }
    // Ids first, so a branch can point at a parent added in the same update.
    for c in &plan.chats_add {
        chat_ids.insert(c.key.clone(), new_id());
    }
    for c in &plan.chats_add {
        let id = chat_ids[&c.key].clone();
        let first = c.messages.first().map_or(now, |m| m.at);
        let last = c.messages.last().map_or(now, |m| m.at);
        let row = ChatRow {
            chat: Chat {
                id: id.clone(),
                course_id: course_id.to_owned(),
                title: c.title.clone(),
                role: c.role,
                unit_ids: c.unit_keys.iter().filter_map(|k| unit_ids.get(k).cloned()).collect(),
                parent_id: c.parent_key.as_ref().and_then(|k| chat_ids.get(k).cloned()),
                excerpt: c.excerpt.clone(),
                branch_message_id: None,
                effort: contract::Effort::Normal,
                mode: None,
                strictness: None,
                status: ChatStatus::Idle,
                error: String::new(),
                created_at: first,
                updated_at: last,
            },
            // No omp session: the first message sent starts one seeded with this transcript.
            session_file: String::new(),
            origin_key: None,
        };
        db::insert_chat(tx, &row)?;
        db::set_origin(tx, Shared::Chats, &id, Some((&c.key, &share::chat_hash(c))))?;
        for m in &c.messages {
            db::insert_message(
                tx,
                &ChatMessage {
                    id: new_id(),
                    chat_id: id.clone(),
                    author: m.author,
                    text: m.text.clone(),
                    tool: m.tool.clone(),
                    widget: m.widget.clone().map(|w| Widget { id: new_id(), ..w }),
                    at: m.at,
                    entry_id: String::new(),
                    lesson: None,
                    outline: None,
                    images: vec![],
                },
            )?;
        }
    }
    if let Some((at, label)) = &plan.exam {
        let mut course = db::course(tx, course_id)?;
        course.exam_at = Some(*at);
        if !label.trim().is_empty() {
            course.exam_label = label.clone();
        }
        db::update_course(tx, &course)?;
    }
    Ok(quizzes)
}

#[cfg(test)]
pub(crate) mod tests;
