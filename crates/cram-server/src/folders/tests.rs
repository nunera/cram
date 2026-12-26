//! Folders against a real database: made by dropping one course on another, emptied by taking courses out, tidied
//! up when a course is deleted, and the routes' answers.

use std::sync::Arc;

use super::*;
use crate::app::App;
use crate::db::{DEFAULT_NAME, NAME_MAX};

fn app(tag: &str) -> Arc<App> {
    crate::share::tests::app("http://127.0.0.1:9", tag)
}

async fn course(app: &App, title: &str) -> String {
    app.create_course(NewCourse {
        title: title.into(),
        subject: String::new(),
        exam_at: None,
        exam_label: String::new(),
        settings: None,
        visibility: None,
    })
    .await
    .expect("course")
    .id
}

async fn folders(app: &App) -> Vec<Folder> {
    app.db.call(|c| db::folders(c)).await.expect("folders")
}

async fn make(app: &App, name: &str, courses: &[&String]) -> Folder {
    let (name, ids) = (name.to_owned(), courses.iter().map(|c| (*c).clone()).collect::<Vec<_>>());
    app.db.call(move |c| db::create_folder(c, &new_id(), &name, &ids, now_ms())).await.expect("folder")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_course_on_another_makes_a_named_folder_of_both_in_order() {
    let app = app("folders-make");
    let (a, b, other) =
        (course(&app, "MATH 251").await, course(&app, "PHYS 206").await, course(&app, "ECEN 214").await);
    let f = make(&app, "  Fall   semester ", &[&b, &a]).await;
    assert_eq!(f.name, "Fall semester");
    assert_eq!(f.course_ids, [b.clone(), a.clone()]);
    assert_eq!(folders(&app).await, [f]);
    let unnamed = make(&app, "  ", &[&other]).await;
    assert_eq!(unnamed.name, DEFAULT_NAME);
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_goes_with_its_last_course_and_not_before() {
    let app = app("folders-empty");
    let (a, b) = (course(&app, "MATH 251").await, course(&app, "PHYS 206").await);
    let f = make(&app, "Math", &[&a, &b]).await;
    let (id, out) = (f.id.clone(), a.clone());
    app.db.call(move |c| db::remove_from_folder(c, &id, &out)).await.expect("out");
    assert_eq!(folders(&app).await[0].course_ids, std::slice::from_ref(&b), "one course left keeps the folder");
    let (id, out) = (f.id.clone(), b.clone());
    app.db.call(move |c| db::remove_from_folder(c, &id, &out)).await.expect("out");
    assert!(folders(&app).await.is_empty(), "the last course took the folder with it");
    let (id, gone) = (f.id.clone(), a.clone());
    let err = app.db.call(move |c| db::remove_from_folder(c, &id, &gone)).await.expect_err("not in it any more");
    assert_eq!(err.status, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_course_moves_between_folders_and_the_emptied_one_goes() {
    let app = app("folders-move");
    let (a, b, c) = (course(&app, "A").await, course(&app, "B").await, course(&app, "C").await);
    let (first, second) = (make(&app, "First", &[&a]).await, make(&app, "Second", &[&b, &c]).await);

    let (to, who) = (second.id.clone(), a.clone());
    let moved = app.db.call(move |db| db::add_to_folder(db, &to, &who, now_ms())).await.expect("moved");
    assert_eq!(moved.course_ids, [b.clone(), c.clone(), a.clone()]);
    assert_eq!(
        folders(&app).await.iter().map(|f| f.id.clone()).collect::<Vec<_>>(),
        std::slice::from_ref(&second.id),
        "First is empty and gone"
    );

    // already in it: stays where it is
    let (to, who) = (second.id.clone(), b.clone());
    let same = app.db.call(move |db| db::add_to_folder(db, &to, &who, now_ms())).await.expect("same");
    assert_eq!(same.course_ids, [b.clone(), c.clone(), a.clone()]);

    // a folder's only course "moved" into its own folder must not take the folder with it
    let lone = make(&app, "Lone", &[&b]).await;
    let (to, who) = (lone.id.clone(), b.clone());
    app.db.call(move |db| db::add_to_folder(db, &to, &who, now_ms())).await.expect("into itself");
    let all = folders(&app).await;
    assert_eq!(all.iter().find(|f| f.id == lone.id).expect("Lone").course_ids, std::slice::from_ref(&b));
    assert_eq!(
        all.iter().find(|f| f.id == second.id).expect("Second").course_ids,
        [c.clone(), a.clone()],
        "b left it for Lone"
    );
    assert!(all.iter().all(|f| f.id != first.id));
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_course_takes_it_out_of_its_folder_and_an_emptied_folder_with_it() {
    let app = app("folders-delete");
    let (a, b) = (course(&app, "A").await, course(&app, "B").await);
    make(&app, "Both", &[&a, &b]).await;
    let id = a.clone();
    app.db.call(move |c| db::delete_course(c, &id)).await.expect("delete");
    assert_eq!(folders(&app).await[0].course_ids, std::slice::from_ref(&b));
    let id = b.clone();
    app.db.call(move |c| db::delete_course(c, &id)).await.expect("delete");
    assert!(folders(&app).await.is_empty());
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_is_tidied_capped_and_never_blank() {
    let app = app("folders-name");
    let a = course(&app, "A").await;
    let f = make(&app, "Old", &[&a]).await;
    let long = "x".repeat(NAME_MAX + 40);
    for (said, kept) in [("  Finals \t week ", "Finals week"), (long.as_str(), &"x".repeat(NAME_MAX))] {
        let (id, said) = (f.id.clone(), said.to_owned());
        let f = app.db.call(move |c| db::rename_folder(c, &id, &said)).await.expect("renamed");
        assert_eq!(f.name, kept);
    }
    let id = f.id.clone();
    let err = app.db.call(move |c| db::rename_folder(c, &id, " \n ")).await.expect_err("blank");
    assert_eq!(err.status, StatusCode::BAD_REQUEST);
    assert_eq!(folders(&app).await[0].name, "x".repeat(NAME_MAX), "a refused rename changes nothing");
    std::fs::remove_dir_all(&app.data).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routes_make_rename_fill_and_empty_folders() {
    let app = app("folders-routes");
    let (a, b, c) = (course(&app, "A").await, course(&app, "B").await, course(&app, "C").await);
    let (base, client) = crate::guard::tests::serve(&app).await;
    let client = client.build().expect("client");
    let url = |p: &str| format!("{base}/api{p}");
    let mut events = app.events.subscribe();

    let made = client
        .post(url("/folders"))
        .json(&NewFolder { name: String::new(), course_ids: vec![a.clone(), b.clone()] })
        .send()
        .await
        .expect("post");
    assert_eq!(made.status(), reqwest::StatusCode::OK);
    let folder: Folder = made.json().await.expect("Folder");
    assert_eq!((folder.name.as_str(), folder.course_ids.len()), (DEFAULT_NAME, 2));
    assert!(matches!(events.recv().await, Ok(Event::FoldersChanged)));

    let renamed = client
        .patch(url(&format!("/folders/{}", folder.id)))
        .json(&FolderPatch { name: "Math".into() })
        .send()
        .await
        .expect("patch");
    assert_eq!(renamed.json::<Folder>().await.expect("Folder").name, "Math");
    let blank = client
        .patch(url(&format!("/folders/{}", folder.id)))
        .json(&FolderPatch { name: "  ".into() })
        .send()
        .await
        .expect("patch");
    assert_eq!(blank.status(), reqwest::StatusCode::BAD_REQUEST);

    let added = client
        .post(url(&format!("/folders/{}/courses", folder.id)))
        .json(&FolderAdd { course_id: c.clone() })
        .send()
        .await
        .expect("add");
    assert_eq!(added.json::<Folder>().await.expect("Folder").course_ids, [a.clone(), b.clone(), c.clone()]);
    let ghost = client
        .post(url(&format!("/folders/{}/courses", folder.id)))
        .json(&FolderAdd { course_id: "nope".into() })
        .send()
        .await
        .expect("add");
    assert_eq!(ghost.status(), reqwest::StatusCode::NOT_FOUND);
    let none = client
        .post(url("/folders"))
        .json(&NewFolder { name: String::new(), course_ids: vec![] })
        .send()
        .await
        .expect("post");
    assert_eq!(none.status(), reqwest::StatusCode::BAD_REQUEST);

    let out = client.delete(url(&format!("/folders/{}/courses/{a}", folder.id))).send().await.expect("remove");
    assert_eq!(out.status(), reqwest::StatusCode::NO_CONTENT);
    let listed: Vec<Folder> = client.get(url("/folders")).send().await.expect("get").json().await.expect("Vec<Folder>");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].course_ids, [b.clone(), c.clone()]);

    let gone = client.delete(url(&format!("/folders/{}", folder.id))).send().await.expect("delete");
    assert_eq!(gone.status(), reqwest::StatusCode::NO_CONTENT);
    let listed: Vec<Folder> = client.get(url("/folders")).send().await.expect("get").json().await.expect("Vec<Folder>");
    assert!(listed.is_empty());
    let still: Vec<Course> = client.get(url("/courses")).send().await.expect("get").json().await.expect("Vec<Course>");
    assert_eq!(still.len(), 3, "removing a folder keeps its courses");
    std::fs::remove_dir_all(&app.data).ok();
}
