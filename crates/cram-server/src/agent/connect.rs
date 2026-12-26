//! Connecting an AI account from CRAM's own pages. The agents run on omp, which comes with the desktop app; a learner
//! needn't know that. A pasted API key is tried with the company it is from, then handed to `omp auth import`; a ChatGPT
//! subscription signs in through `omp login` in a window. After either, the agents use that account, and CRAM
//! looks for them again, so nothing has to be restarted.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use contract::{AgentInfo, AiAccount, Event};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;

use super::NOT_INSTALLED;
use crate::app::AppRef;
use crate::error::{ApiErr, ApiResult};
use crate::platform;

/// Keeping a key takes omp a second or two; this long means it is stuck.
const KEEP_TIMEOUT: Duration = Duration::from_secs(60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// Google's free plan leaves out the model omp would pick (ai.google.dev/pricing), so a free key would connect and
/// then fail on the first message. This one is free.
const FREE_GEMINI: &str = "google/gemini-4-hydrogen";
/// omp's names for the accounts CRAM can connect.
const ACCOUNTS: [&str; 5] = ["anthropic", "openai", "openai-codex", "google", "openrouter"];

/// A company whose API keys CRAM takes.
struct Company {
    /// omp's name for it.
    id: &'static str,
    name: &'static str,
    /// How its keys start.
    starts: &'static [&'static str],
    /// An address that answers a right key, for free, and refuses a wrong one.
    check: &'static str,
    /// The header it takes the key in, and what goes before the key.
    header: (&'static str, &'static str),
}

const COMPANIES: [Company; 4] = [
    Company {
        id: "anthropic",
        name: "Anthropic",
        starts: &["sk-ant-"],
        check: "https://api.anthropic.com/v1/models?limit=1",
        header: ("x-api-key", ""),
    },
    Company {
        id: "openrouter",
        name: "OpenRouter",
        starts: &["sk-or-"],
        check: "https://openrouter.ai/api/v1/key",
        header: ("authorization", "Bearer "),
    },
    // after the two whose keys start the same way and go on
    Company {
        id: "openai",
        name: "OpenAI",
        starts: &["sk-"],
        check: "https://api.openai.com/v1/models",
        header: ("authorization", "Bearer "),
    },
    Company {
        id: "google",
        name: "Google",
        starts: &["AIza", "AQ."],
        check: "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1",
        header: ("x-goog-api-key", ""),
    },
];

impl Company {
    /// Whose key this is, by how it starts.
    fn of(key: &str) -> Option<&'static Company> {
        let (company, start) =
            COMPANIES.iter().find_map(|c| c.starts.iter().find(|s| key.starts_with(**s)).map(|s| (c, *s)))?;
        (key.len() > start.len() && key.bytes().all(|b| b.is_ascii_graphic())).then_some(company)
    }

    /// Asks the company whether the key is right, so a half-copied one is caught here and not in the first lesson.
    async fn check(&self, key: &str, at: Option<&str>) -> ApiResult<()> {
        let url = at.map_or_else(|| self.check.to_owned(), |base| format!("{base}/{}", self.id));
        let (header, before) = self.header;
        let answer = reqwest::Client::new()
            .get(url)
            .header(header, format!("{before}{key}"))
            .header("anthropic-version", "2023-06-01")
            .timeout(CHECK_TIMEOUT)
            .send()
            .await
            .map_err(|_| {
                ApiErr::unavailable(format!(
                    "CRAM couldn't reach {} to check the key. Is this computer online? Then try again.",
                    self.name
                ))
            })?;
        // Google says 400 for a wrong key and 403 for a blocked one; elsewhere 403 is a key kept to some uses
        let wrong = match answer.status().as_u16() {
            401 => true,
            400 | 403 => self.id == "google",
            _ => false,
        };
        if wrong {
            return Err(ApiErr::bad(format!(
                "{} says this key isn't right. Copy the whole key again and paste it here.",
                self.name
            )));
        }
        Ok(())
    }
}

/// omp's settings for CRAM's agents alone (`--config`), beside the learner's own: which account they use.
pub fn settings_file(data: &Path) -> PathBuf {
    data.join("agents.yml")
}

/// From now on the agents use this account: the one connected last, not the one omp happens to like best.
async fn prefer(app: &AppRef, account: &str) -> std::io::Result<()> {
    let others: Vec<&str> = ACCOUNTS.into_iter().filter(|a| *a != account).collect();
    let mut settings = json!({ "disabledProviders": others });
    if account == "google" {
        settings["modelRoles"] = json!({ "default": FREE_GEMINI });
    }
    // JSON is YAML too
    tokio::fs::write(settings_file(&app.data), settings.to_string()).await
}

fn program(app: &AppRef) -> ApiResult<&Path> {
    app.agents.program.as_deref().ok_or_else(|| ApiErr::unavailable(NOT_INSTALLED))
}

/// Checks and keeps an API key for the agents, and answers whether they run now. `CRAM_KEY_CHECK_URL` stands in for the
/// companies' servers in tests.
pub async fn use_key(app: &AppRef, key: &str) -> ApiResult<AgentInfo> {
    let at = std::env::var("CRAM_KEY_CHECK_URL").ok().filter(|v| !v.is_empty());
    use_key_at(app, key, at.as_deref()).await
}

async fn use_key_at(app: &AppRef, key: &str, at: Option<&str>) -> ApiResult<AgentInfo> {
    let key = key.trim();
    let company = Company::of(key).ok_or_else(|| {
        ApiErr::bad(
            "That doesn't look like an API key. A key is one long word: Google's start with AIza, OpenAI's with sk- \
             and Anthropic's with sk-ant-.",
        )
    })?;
    let program = program(app)?;
    company.check(key, at).await?;
    keep(program, company.id, key).await?;
    prefer(app, company.id).await?;
    Ok(app.agents.look_again(app).await)
}

/// Has omp keep the key. It goes in on stdin: a command line can be read by every program on the computer.
async fn keep(program: &Path, provider: &str, key: &str) -> ApiResult<()> {
    let failed = |why: String| ApiErr::unavailable(format!("The key couldn't be kept: {why}"));
    let mut child = platform::command(program)
        .args(["auth", "import", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let credential = json!({ "provider": provider, "credential": { "type": "api_key", "key": key } });
    let document = json!({ "version": 1, "credentials": [credential] }).to_string();
    let keeping = async {
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin.write_all(document.as_bytes()).await?;
        drop(stdin);
        child.wait_with_output().await
    };
    let out = tokio::time::timeout(KEEP_TIMEOUT, keeping)
        .await
        .map_err(|_| failed("it took too long.".to_owned()))?
        .map_err(|e| failed(e.to_string()))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return Err(failed(said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given").to_owned()));
    }
    Ok(())
}

fn id_of(account: AiAccount) -> &'static str {
    match account {
        AiAccount::ChatGpt => "openai-codex",
    }
}

/// Opens the sign-in of a subscription in a window of its own. When it closes, CRAM looks for the agents again.
pub fn sign_in(app: &AppRef, account: AiAccount) -> ApiResult<()> {
    let account = id_of(account);
    let mut window = open(program(app)?, &format!("login {account}"))?;
    let app = Arc::clone(app);
    tokio::spawn(async move {
        let _ = window.wait().await;
        signed_in(&app, account).await;
    });
    Ok(())
}

/// After signing in from a terminal, where no window could open: whether the agents run now.
pub async fn check(app: &AppRef, account: AiAccount) -> AgentInfo {
    signed_in(app, id_of(account)).await;
    app.agents.info(app).await
}

/// A sign-in is over. Whether it worked shows in whether the agents run on that account alone; if they don't,
/// whatever account there was before stays in use.
async fn signed_in(app: &AppRef, account: &str) {
    let had_one = app.agents.info(app).await.available;
    let file = settings_file(&app.data);
    let before = tokio::fs::read(&file).await.ok();
    if let Err(e) = prefer(app, account).await {
        tracing::warn!("keeping which account to use: {e}");
    }
    if !app.agents.detect_again(app).await.available {
        let put_back = match &before {
            Some(settings) => tokio::fs::write(&file, settings).await,
            None => tokio::fs::remove_file(&file).await,
        };
        if let Err(e) = put_back {
            tracing::warn!("putting back which account to use: {e}");
        }
        if had_one {
            app.agents.detect_again(app).await;
        }
    }
    app.emit(Event::AgentChanged);
}

#[cfg(windows)]
fn open(program: &Path, login: &str) -> ApiResult<Child> {
    platform::window("Connect your AI account", program, login)
        .map_err(|e| ApiErr::unavailable(format!("The sign-in window couldn't open: {e}")))
}

/// Other systems have no one terminal to open, so the learner runs it.
#[cfg(not(windows))]
fn open(program: &Path, login: &str) -> ApiResult<Child> {
    Err(ApiErr::unavailable(format!("Open a terminal and run: {} {login}", program.display())))
}

#[cfg(test)]
mod tests {
    use contract::{ChatRole, ChatStatus, Course, Effort, NewChat, NewCourse};
    use tokio::sync::broadcast;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::{Agents, NO_ACCOUNT, chat};
    use crate::app::{App, new_id};
    use crate::db::Db;
    use crate::platform::tests::stand_in;
    use crate::share::Imports;
    use crate::share_client::ShareClient;

    /// An omp with no account until it is given one (listed in `signed-in` beside it), or with every one it has set
    /// aside by its settings: it says so and stops, as the real one does. Its models `m` (its pick) and `big` are of the
    /// account it runs on, and it ends every turn at once. Its command lines go to `args.txt`, an imported key to
    /// `imported.json`.
    const STUB: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$@" >> "$dir/args.txt"
case "$1" in
  login) echo "$2" >> "$dir/signed-in"; exit 0 ;;
  auth)
    cat > "$dir/imported.json"
    sed -n 's/.*"provider":"\([a-z-]*\)".*/\1/p' "$dir/imported.json" >> "$dir/signed-in"
    echo >> "$dir/signed-in"
    exit 0 ;;
esac
settings=/dev/null
while [ $# -gt 0 ]; do
  if [ "$1" = --config ]; then settings=$2; fi
  shift
done
on=
for account in $(cat "$dir/signed-in" 2>/dev/null); do
  grep -q "\"$account\"" "$settings" || on=$account
done
if [ -z "$on" ]; then
  echo 'No default model selected. Use /login, set an API key environment variable, or select a local model.' >&2
  exit 1
fi
echo '{"type":"ready"}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":"\(c[0-9]*\)".*/\1/p')
  m="{\"provider\":\"$on\",\"id\":\"m\"}"
  big="{\"provider\":\"$on\",\"id\":\"big\"}"
  echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true,\"data\":{\"model\":$m,\"models\":[$big,$m]}}"
  case "$line" in *'"type":"prompt"'*) echo '{"type":"prompt_result","id":"p1","status":"completed"}' ;; esac
done
"#;

    /// An app with that omp, and the omp's folder.
    fn app(tag: &str) -> (Arc<App>, PathBuf) {
        let data = std::env::temp_dir().join(format!("cram-connect-{tag}-{}", new_id()));
        let bin = data.join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let omp = stand_in(&bin, "omp", STUB);
        let (events, _) = broadcast::channel(16);
        let app = Arc::new(App {
            db: Db::open(&data.join("cram.db")).expect("db"),
            events,
            data,
            agents: Agents::new(Some(omp)),
            shutdown: CancellationToken::new(),
            share: ShareClient::new("http://127.0.0.1:9"),
            imports: Imports::default(),
            fitting: Default::default(),
            together: Default::default(),
            auth: Default::default(),
        });
        (app, bin)
    }

    #[tokio::test]
    async fn without_an_account_the_agents_are_off_until_cram_looks_again() {
        let (app, bin) = app("look");
        let off = app.agents.info(&app).await;
        assert!(off.installed && !off.available, "{off:?}");
        assert_eq!(off.error, NO_ACCOUNT, "said plainly, without omp's own words");

        // connected elsewhere since: known once CRAM looks, and every open page is told
        std::fs::write(bin.join("signed-in"), "anthropic\n").expect("signed in");
        assert!(!app.agents.info(&app).await.available, "looked once, remembered");
        let mut events = app.events.subscribe();
        let on = app.agents.look_again(&app).await;
        assert!(on.installed && on.available, "{on:?}");
        assert_eq!(
            (on.models.as_slice(), on.model.as_str()),
            (&["anthropic/big".into(), "anthropic/m".into()][..], "anthropic/m")
        );
        assert_eq!(events.try_recv().expect("an event"), Event::AgentChanged);
        assert!(app.agents.info(&app).await.available);
        std::fs::remove_dir_all(&app.data).ok();
    }

    /// The companies' own servers, stood in for: `/<company>` takes a key with "good" in it, in that company's header.
    async fn companies() -> String {
        use axum::http::{HeaderMap, StatusCode};
        let answer = |header: &'static str, before: &'static str, refusal: StatusCode| {
            axum::routing::get(move |headers: HeaderMap| async move {
                let key = headers.get(header).and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix(before));
                if key.is_some_and(|k| k.contains("good")) { StatusCode::OK } else { refusal }
            })
        };
        let router = axum::Router::new()
            .route("/anthropic", answer("x-api-key", "", StatusCode::UNAUTHORIZED))
            .route("/openai", answer("authorization", "Bearer ", StatusCode::UNAUTHORIZED))
            .route("/openrouter", answer("authorization", "Bearer ", StatusCode::UNAUTHORIZED))
            .route("/google", answer("x-goog-api-key", "", StatusCode::BAD_REQUEST));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
        base
    }

    fn settings(app: &App) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(settings_file(&app.data)).expect("settings")).expect("json")
    }

    #[tokio::test]
    async fn a_pasted_key_goes_to_its_company_and_turns_the_agents_on() {
        let companies = companies().await;
        for (key, provider) in [
            ("sk-ant-api03-good", "anthropic"),
            ("sk-proj-good", "openai"),
            ("AIzaSyGood-good", "google"),
            ("  sk-or-v1-good\n", "openrouter"),
        ] {
            let (app, bin) = app("key");
            assert!(!app.agents.info(&app).await.available);
            let on = use_key_at(&app, key, Some(&companies)).await.expect("kept");
            assert!(on.available, "{provider}: {on:?}");
            let kept: serde_json::Value =
                serde_json::from_slice(&std::fs::read(bin.join("imported.json")).expect("imported")).expect("json");
            assert_eq!(
                kept,
                json!({ "version": 1, "credentials": [
                    { "provider": provider, "credential": { "type": "api_key", "key": key.trim() } }
                ] })
            );
            let args = std::fs::read_to_string(bin.join("args.txt")).expect("args");
            assert!(!args.contains(key.trim()), "a key is never on a command line, where other programs see it");
            assert!(
                args.lines().last().expect("a start").contains("--config"),
                "the agents read CRAM's settings: {args}"
            );
            std::fs::remove_dir_all(&app.data).ok();
        }
    }

    #[tokio::test]
    async fn the_account_connected_last_is_the_one_used() {
        let companies = companies().await;
        let (app, _) = app("last");
        use_key_at(&app, "AIza-good", Some(&companies)).await.expect("google");
        let google = settings(&app);
        assert_eq!(
            google["modelRoles"]["default"], FREE_GEMINI,
            "a free Google key can't use the model omp would pick"
        );
        let off = |s: &serde_json::Value| {
            serde_json::from_value::<Vec<String>>(s["disabledProviders"].clone()).expect("list")
        };
        assert!(off(&google).iter().any(|p| p == "anthropic") && !off(&google).iter().any(|p| p == "google"));

        use_key_at(&app, "sk-ant-good", Some(&companies)).await.expect("anthropic");
        let claude = settings(&app);
        assert!(claude.get("modelRoles").is_none(), "omp's own pick: {claude}");
        assert!(off(&claude).iter().any(|p| p == "google") && !off(&claude).iter().any(|p| p == "anthropic"));
        std::fs::remove_dir_all(&app.data).ok();
    }

    async fn course(app: &AppRef) -> Course {
        app.create_course(NewCourse {
            title: "Calculus".into(),
            subject: String::new(),
            exam_at: None,
            exam_label: String::new(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course")
    }

    #[tokio::test]
    async fn an_agent_is_told_a_model_of_the_account_in_use() {
        let (app, _) = app("model");
        let mut course = course(&app).await;
        let named = |course: &Course| {
            let spec =
                app.agents.spawn_spec(&app, course, Path::new("p.md"), None, false, Effort::Normal).expect("spec");
            spec.args.windows(2).find(|w| w[0] == "--model").map(|w| w[1].clone())
        };
        // the learner's own omp and its accounts: omp picks, or the course's model
        assert_eq!(named(&course), None);
        course.settings.model = "groq/llama".into();
        assert_eq!(named(&course).as_deref(), Some("groq/llama"));

        use_key_at(&app, "sk-ant-good", Some(&companies().await)).await.expect("anthropic");
        assert_eq!(named(&course).as_deref(), Some("anthropic/m"), "that model went with its account");
        course.settings.model = "anthropic/big".into();
        assert_eq!(named(&course).as_deref(), Some("anthropic/big"), "the course's, while the account has it");
        course.settings.model.clear();
        let always = named(&course);
        assert_eq!(always.as_deref(), Some("anthropic/m"), "a chat begun on another account can't restore its own");
        std::fs::remove_dir_all(&app.data).ok();
    }

    #[tokio::test]
    async fn an_open_chat_moves_to_the_new_account_with_its_next_turn() {
        let companies = companies().await;
        let (app, bin) = app("moves");
        use_key_at(&app, "AIza-good", Some(&companies)).await.expect("google");
        let course = course(&app).await;
        let new = NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Guide,
            unit_ids: vec![],
            message: "What is a limit?".into(),
            excerpt: String::new(),
            effort: None,
        };
        let id = chat::create(&app, new, vec![]).await.expect("chat").id;
        let turn_over = async || {
            for _ in 0..200 {
                let id = id.clone();
                let row = app.db.call(move |c| crate::db::chat(c, &id)).await.expect("row");
                if row.chat.status == ChatStatus::Ready {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("the turn never ended");
        };
        // the model of each process this chat has had
        let started = || -> Vec<String> {
            let args = std::fs::read_to_string(bin.join("args.txt")).expect("args");
            let chats = args.lines().filter(|l| l.contains("--session-dir"));
            chats
                .map(|l| l.split("--model ").nth(1).unwrap_or_default().split(' ').next().unwrap_or_default().into())
                .collect()
        };
        turn_over().await;
        chat::send(&app, &id, "And a derivative?".into(), vec![]).await.expect("sent");
        turn_over().await;
        assert_eq!(started(), ["google/m"], "one process takes turn after turn");

        use_key_at(&app, "sk-ant-good", Some(&companies)).await.expect("anthropic");
        chat::send(&app, &id, "And an integral?".into(), vec![]).await.expect("sent");
        turn_over().await;
        assert_eq!(started(), ["google/m", "anthropic/m"]);
        tokio::time::sleep(Duration::from_millis(500)).await;
        turn_over().await; // the old process leaving doesn't make the chat look asleep
        std::fs::remove_dir_all(&app.data).ok();
    }

    #[tokio::test]
    async fn a_key_that_would_not_work_is_refused_in_plain_words_and_not_kept() {
        let companies = companies().await;
        let (app, bin) = app("no-key");
        for bad in ["", "hello", "my password", "sk-", "sk-ant-", "sk-two words"] {
            let err = use_key_at(&app, bad, Some(&companies)).await.expect_err(bad);
            assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST);
            assert!(err.message.contains("doesn't look like an API key"), "{bad}: {}", err.message);
        }
        for (bad, company) in [("sk-ant-old", "Anthropic"), ("sk-old", "OpenAI"), ("AIzaOld", "Google")] {
            let err = use_key_at(&app, bad, Some(&companies)).await.expect_err(bad);
            assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST);
            assert!(err.message.starts_with(&format!("{company} says")), "{}", err.message);
            assert!(!err.message.contains(bad), "the key isn't repeated");
        }
        let err = use_key_at(&app, "sk-good", Some("http://127.0.0.1:9")).await.expect_err("nobody there");
        assert_eq!(err.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert!(err.message.contains("couldn't reach OpenAI"), "{}", err.message);
        assert!(!bin.join("args.txt").exists() && !settings_file(&app.data).exists(), "nothing was started or kept");
        std::fs::remove_dir_all(&app.data).ok();
    }

    #[tokio::test]
    async fn signing_in_opens_a_window_and_cram_carries_on_once_it_closes() {
        let (app, bin) = app("sign-in");
        assert!(!app.agents.info(&app).await.available);
        let mut events = app.events.subscribe();
        let opened = sign_in(&app, AiAccount::ChatGpt);
        if cfg!(windows) {
            opened.expect("a window");
            let event = tokio::time::timeout(Duration::from_secs(30), events.recv()).await.expect("in time");
            assert_eq!(event.expect("an event"), Event::AgentChanged);
            assert_eq!(std::fs::read_to_string(bin.join("signed-in")).expect("signed in").trim(), "openai-codex");
            assert!(app.agents.info(&app).await.available);
            assert!(!settings(&app)["disabledProviders"].to_string().contains("openai-codex"));
        } else {
            // no one way to open a terminal here: the page shows the command instead
            let err = opened.expect_err("no window");
            assert!(err.message.contains("omp login openai-codex"), "{}", err.message);
        }
        std::fs::remove_dir_all(&app.data).ok();
    }

    #[tokio::test]
    async fn a_sign_in_given_up_leaves_the_account_there_was() {
        let (app, bin) = app("given-up");
        signed_in(&app, "anthropic").await;
        assert!(!app.agents.info(&app).await.available && !settings_file(&app.data).exists(), "nothing before it");

        use_key_at(&app, "AIza-good", Some(&companies().await)).await.expect("google");
        let before = settings(&app);
        let mut events = app.events.subscribe();
        signed_in(&app, "openai-codex").await;
        assert_eq!(settings(&app), before);
        assert!(app.agents.info(&app).await.available, "still on the key");
        // as `sign_in` sees it when its window closes, and as the page asks once it was done in a terminal
        assert_eq!(events.try_recv().expect("told"), Event::AgentChanged);
        assert!(events.try_recv().is_err(), "told once: a page never sees the tutor go off in between");

        std::fs::write(bin.join("signed-in"), "google\nopenai-codex\n").expect("signs in");
        assert!(check(&app, AiAccount::ChatGpt).await.available);
        assert!(settings(&app)["disabledProviders"].to_string().contains("google"), "the last one connected is used");
        std::fs::remove_dir_all(&app.data).ok();
    }
}
