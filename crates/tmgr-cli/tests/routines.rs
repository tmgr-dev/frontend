mod common;
use common::*;
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

fn routine_task_json(id: u64, title: &str, recurring: bool) -> Value {
    json!({
        "id": id,
        "title": title,
        "description": "Transfer rent",
        "workspace_id": 2,
        "routine_category": "home",
        "priority": "high",
        "approximately_time": 15,
        "recurring": recurring,
        "created_at": "2026-10-12T08:00:00Z",
        "updated_at": "2026-10-12T08:00:00Z"
    })
}

async fn mock_post_json(env: &Env, p: &str, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path(p))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&env.server)
        .await;
}

async fn mock_put_json(env: &Env, p: &str, body: Value) {
    Mock::given(method("PUT"))
        .and(path(p))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&env.server)
        .await;
}

async fn mock_delete_204(env: &Env, p: &str) {
    Mock::given(method("DELETE"))
        .and(path(p))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(204))
        .mount(&env.server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_add_monthly_sends_exact_java_payload_and_matches_schema() {
    let env = Env::new().await;
    env.login_seed();
    env.mock_workspaces().await;
    mock_post_json(
        &env,
        "/api/daily-routines/tasks/recurring",
        201,
        routine_task_json(77, "Pay rent", true),
    )
    .await;

    let out = env
        .cmd()
        .args([
            "routine",
            "add",
            "--ws",
            "work",
            "Pay rent",
            "--repeat",
            "monthly",
            "--day",
            "1",
            "--time",
            "9:00",
            "--remind",
            "30m",
            "--duration",
            "15",
            "--priority",
            "high",
            "--desc",
            "Transfer rent",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));

    let v = stdout_json(&out);
    assert_valid("routine", &v);
    assert_eq!(v["data"]["routine"]["id"], 77);
    assert_eq!(v["data"]["routine"]["title"], "Pay rent");
    assert_eq!(v["data"]["routine"]["is_recurring"], true);
    assert_eq!(v["data"]["routine"]["recurrence"]["frequency"], "MONTHLY");
    assert_eq!(v["data"]["routine"]["recurrence"]["day_of_frequency"], 1);
    assert_eq!(v["data"]["routine"]["recurrence"]["time"], "09:00");
    assert_eq!(v["data"]["routine"]["recurrence"]["reminder_min"], 30);

    let reqs = env.requests_to("/api/daily-routines/tasks/recurring").await;
    assert_eq!(reqs.len(), 1);
    let sent: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(sent["workspace_id"], 2);
    assert_eq!(sent["title"], "Pay rent");
    assert_eq!(sent["description"], "Transfer rent");
    assert_eq!(sent["priority"], "high");
    assert_eq!(sent["approximately_time"], 15);
    assert_eq!(sent["recurrence"]["frequency"], "MONTHLY");
    assert_eq!(sent["recurrence"]["interval"], 1);
    assert_eq!(sent["recurrence"]["day_of_frequency"], 1);
    assert_eq!(sent["recurrence"]["time"], "09:00");
    assert_eq!(sent["recurrence"]["reminder_min"], 30);
    assert_eq!(sent["recurrence"]["duration_min"], 15);
    assert_no_secrets(&out);
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_create_weekly_normalizes_days_and_supports_stdin_and_desc_file() {
    let env = Env::new().await;
    env.login_seed();
    env.mock_workspaces().await;
    mock_post_json(
        &env,
        "/api/daily-routines/tasks/recurring",
        201,
        routine_task_json(81, "Gym", true),
    )
    .await;

    let out = env
        .cmd()
        .args([
            "routine",
            "create",
            "-",
            "--repeat",
            "weekly",
            "--day",
            "mon,Wed,fri,mo",
            "--time",
            "07:30",
            "--remind",
            "1h",
            "--json",
        ])
        .write_stdin("Gym\nLeg day and cardio\n")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let v = stdout_json(&out);
    assert_valid("routine", &v);

    let reqs = env.requests_to("/api/daily-routines/tasks/recurring").await;
    let sent: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(sent["title"], "Gym");
    assert_eq!(sent["description"], "Leg day and cardio");
    assert_eq!(sent["recurrence"]["frequency"], "WEEKLY");
    assert_eq!(
        sent["recurrence"]["days_of_week"],
        json!(["MON", "WED", "FRI"])
    );
    assert_eq!(sent["recurrence"]["reminder_min"], 60);

    let desc_path = env.tmp.path().join("routine.md");
    std::fs::write(&desc_path, "Notes from file").unwrap();
    let out = env
        .cmd()
        .args([
            "routine",
            "add",
            "Yearly check",
            "--repeat",
            "yearly",
            "--month",
            "3",
            "--day",
            "15",
            "--desc-file",
            desc_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let reqs = env.requests_to("/api/daily-routines/tasks/recurring").await;
    let sent2: Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_eq!(sent2["description"], "Notes from file");
    assert_eq!(sent2["recurrence"]["frequency"], "YEARLY");
    assert_eq!(sent2["recurrence"]["month"], 2);
    assert_eq!(sent2["recurrence"]["day_of_frequency"], 15);
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_add_plain_uses_non_recurring_endpoint() {
    let env = Env::new().await;
    env.login_seed();
    env.mock_workspaces().await;
    mock_post_json(
        &env,
        "/api/daily-routines/tasks",
        201,
        routine_task_json(90, "One-off checklist", false),
    )
    .await;

    let out = env
        .cmd()
        .args(["routine", "add", "One-off checklist", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let v = stdout_json(&out);
    assert_valid("routine", &v);
    assert_eq!(v["data"]["routine"]["is_recurring"], false);

    let reqs = env.requests_to("/api/daily-routines/tasks").await;
    assert_eq!(reqs.len(), 1);
    let sent: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(sent["title"], "One-off checklist");
    assert!(sent.get("recurrence").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_show_update_and_rm_roundtrip() {
    let env = Env::new().await;
    env.login_seed();
    env.mock_json(
        "/api/daily-routines/tasks/42",
        json!({
            "id": 42,
            "title": "Morning\u{1b}[31m standup",
            "description": "Line 1\nLine 2\u{1b}[31m",
            "workspace_id": 1,
            "routine_category": "work",
            "priority": "medium",
            "approximately_time": 15,
            "recurring": true,
            "created_at": "2026-10-12T08:00:00Z",
            "updated_at": "2026-10-12T08:00:00Z"
        }),
    )
    .await;
    mock_put_json(
        &env,
        "/api/daily-routines/tasks/42",
        routine_task_json(42, "Evening standup", true),
    )
    .await;
    mock_delete_204(&env, "/api/daily-routines/tasks/42").await;

    let show_json = env
        .cmd()
        .args(["routine", "show", "42", "--json"])
        .output()
        .unwrap();
    assert!(show_json.status.success(), "{}", text(&show_json.stderr));
    let v = stdout_json(&show_json);
    assert_valid("routine", &v);
    assert_eq!(v["data"]["routine"]["id"], 42);
    assert_eq!(v["data"]["routine"]["category"], "work");

    let show_human = env.cmd().args(["routine", "show", "42"]).output().unwrap();
    assert!(show_human.status.success());
    let hs = text(&show_human.stdout);
    assert!(!hs.contains('\u{1b}'), "{hs}");
    assert!(
        hs.contains("id 42") && hs.contains("Morning [31m standup"),
        "{hs}"
    );

    let upd = env
        .cmd()
        .args([
            "routine",
            "update",
            "42",
            "--title",
            "Evening standup",
            "--category",
            "work",
            "--repeat",
            "weekly",
            "--day",
            "tue,thu",
            "--time",
            "18:00",
            "--remind",
            "10",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(upd.status.success(), "{}", text(&upd.stderr));
    let uv = stdout_json(&upd);
    assert_valid("routine", &uv);
    let put_reqs = env.requests_to("/api/daily-routines/tasks/42").await;
    let put_req = put_reqs
        .iter()
        .find(|r| r.method.as_str() == "PUT")
        .unwrap();
    let put_body: Value = serde_json::from_slice(&put_req.body).unwrap();
    assert_eq!(put_body["title"], "Evening standup");
    assert_eq!(put_body["routine_category"], "work");
    assert_eq!(put_body["is_recurring"], true);
    assert_eq!(put_body["recurrence"]["frequency"], "WEEKLY");
    assert_eq!(
        put_body["recurrence"]["days_of_week"],
        json!(["TUE", "THU"])
    );
    assert_eq!(put_body["recurrence"]["time"], "18:00");
    assert_eq!(put_body["recurrence"]["reminder_min"], 10);

    let clear = env
        .cmd()
        .args(["routine", "update", "42", "--repeat", "none", "--json"])
        .output()
        .unwrap();
    assert!(clear.status.success(), "{}", text(&clear.stderr));
    let cv = stdout_json(&clear);
    assert_valid("routine", &cv);
    assert_eq!(cv["data"]["routine"]["is_recurring"], false);

    let del = env
        .cmd()
        .args(["routine", "rm", "42", "--json"])
        .output()
        .unwrap();
    assert!(del.status.success(), "{}", text(&del.stderr));
    let dv = stdout_json(&del);
    assert_valid("routine_deleted", &dv);
    assert_eq!(dv["data"]["id"], 42);
    assert_eq!(dv["data"]["deleted"], true);

    let del_alias = env
        .cmd()
        .args(["routine", "delete", "42"])
        .output()
        .unwrap();
    assert!(del_alias.status.success(), "{}", text(&del_alias.stderr));
    assert!(text(&del_alias.stdout).contains("deleted routine id 42"));
}

#[tokio::test(flavor = "multi_thread")]
async fn tmgr_add_with_routine_flag_delegates_to_routine_creation() {
    let env = Env::new().await;
    env.login_seed();
    env.mock_workspaces().await;
    mock_post_json(
        &env,
        "/api/daily-routines/tasks/recurring",
        201,
        routine_task_json(99, "Daily review", true),
    )
    .await;

    let out = env
        .cmd()
        .args([
            "add",
            "--ws",
            "work",
            "--routine",
            "Daily review",
            "--repeat",
            "daily",
            "--interval",
            "2",
            "--time",
            "17:00",
            "--remind",
            "15",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let v = stdout_json(&out);
    assert_valid("routine", &v);
    assert_eq!(v["data"]["routine"]["id"], 99);

    let reqs = env.requests_to("/api/daily-routines/tasks/recurring").await;
    assert_eq!(reqs.len(), 1);
    let sent: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(sent["workspace_id"], 2);
    assert_eq!(sent["recurrence"]["frequency"], "DAILY");
    assert_eq!(sent["recurrence"]["interval"], 2);
    assert_eq!(sent["recurrence"]["time"], "17:00");
    assert_eq!(sent["recurrence"]["reminder_min"], 15);
    assert!(env.requests_to("/api/tasks").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_and_add_validation_errors_refuse_before_network() {
    let env = Env::new().await;
    env.login_seed();

    let cases: &[&[&str]] = &[
        &["add", "Normal task", "--repeat", "daily"],
        &["add", "Normal task", "--time", "09:00"],
        &["add", "Normal task", "--remind", "15"],
        &["routine", "add", "Weekly", "--repeat", "weekly"],
        &["routine", "add", "Monthly", "--repeat", "monthly"],
        &[
            "routine", "add", "Monthly", "--repeat", "monthly", "--day", "32",
        ],
        &[
            "routine", "add", "Daily", "--repeat", "daily", "--day", "mon",
        ],
        &[
            "routine", "add", "Yearly", "--repeat", "yearly", "--day", "15",
        ],
        &["routine", "add", "No repeat", "--remind", "15"],
        &["routine", "add", "No repeat time", "--time", "14:00"],
        &[
            "routine", "add", "Bad time", "--repeat", "daily", "--time", "25:00",
        ],
        &["routine", "add", "Bad prio", "--priority", "urgent"],
        &["routine", "update", "42"],
        &[
            "routine", "update", "42", "--repeat", "none", "--remind", "10",
        ],
        &[
            "routine", "update", "42", "--repeat", "none", "--time", "09:00",
        ],
        &["routine", "update", "42", "--remind", "10"],
        &["routine", "update", "42", "--day", "mon", "--month", "3"],
        &["routine", "update", "42", "--time", "09:00"],
        &["routine", "update", "42", "--category", "bogus"],
        &["routine", "show", "abc"],
        &["routine", "rm", "0"],
    ];

    for args in cases {
        let out = env.cmd().args(*args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, got {:?}: {}",
            out.status.code(),
            text(&out.stderr)
        );
    }
    assert!(env.server.received_requests().await.unwrap().is_empty());
}
