use super::*;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use base64::Engine;
use talaan_core::Entry;
use tower::ServiceExt;

const SUFFIX: &str = "dc=example,dc=org";
const ALICE: &str = "uid=alice,ou=people,dc=example,dc=org";

struct World {
    dir: Arc<Directory>,
    _tmp: tempfile::TempDir,
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let store = talaan_store_redb::RedbStore::open(&tmp.path().join("t.redb")).unwrap();
    let dir = Arc::new(
        Directory::new(
            Arc::new(store),
            vec![],
            SUFFIX,
            "cn=admin,dc=example,dc=org",
            "adminpw",
        )
        .unwrap()
        .with_api_token(Some("tok".into())),
    );
    dir.bootstrap(&[SUFFIX.to_string()]).unwrap();
    dir.add(
        &Principal::Admin("cn=test".into()),
        Entry::new(ALICE)
            .with("objectClass", &["top", "inetOrgPerson"])
            .with("uid", &["alice"])
            .with("cn", &["Alice Reyes"])
            .with("sn", &["Reyes"])
            .with("userPassword", &["secret123"]),
    )
    .unwrap();
    World { dir, _tmp: tmp }
}

fn basic(u: &str, p: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"))
    )
}

async fn rpc(
    w: &World,
    writes: bool,
    auth: &str,
    body: Value,
    origin: Option<&str>,
) -> (StatusCode, Value) {
    let app = router(
        w.dir.clone(),
        McpConfig {
            allow_writes: writes,
        },
    );
    let mut b = Request::post("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::HOST, "talaan.local:8080")
        .header(header::AUTHORIZATION, auth);
    if let Some(o) = origin {
        b = b.header(header::ORIGIN, o);
    }
    let r = app
        .oneshot(b.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = r.status();
    let bytes = to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn call(name: &str, args: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } })
}

#[tokio::test]
async fn handshake_auth_origin_and_notifications() {
    let w = world();
    let (s, v) = rpc(&w, false, "Bearer tok", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } }), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    assert!(v["result"]["capabilities"]["tools"].is_object());
    let (_, v) = rpc(&w, false, "Bearer tok", json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } }), None).await;
    assert_eq!(
        v["result"]["protocolVersion"], VERSIONS[0],
        "unknown version: offer ours"
    );

    let (s, _) = rpc(
        &w,
        false,
        "Bearer tok",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (s, _) = rpc(
        &w,
        false,
        "Bearer wrong",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = rpc(
        &w,
        false,
        "Bearer tok",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "a foreign web page can't drive it"
    );
    let (s, _) = rpc(
        &w,
        false,
        "Bearer tok",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
        Some("http://talaan.local:8080"),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = rpc(
        &w,
        false,
        "Bearer tok",
        json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" }),
        None,
    )
    .await;
    assert_eq!(v["error"]["code"], -32601);
}

#[tokio::test]
async fn reads_writes_and_history() {
    let w = world();
    // Read-only by default: write tools are neither listed nor callable.
    let (_, v) = rpc(
        &w,
        false,
        "Bearer tok",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        None,
    )
    .await;
    let names: Vec<&str> = v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"search_entries") && !names.contains(&"delete_entry"));
    let (_, v) = rpc(
        &w,
        false,
        "Bearer tok",
        call("delete_entry", json!({ "dn": ALICE })),
        None,
    )
    .await;
    assert_eq!(v["result"]["isError"], true);
    assert!(w.dir.store().get(ALICE).unwrap().is_some());

    let (_, v) = rpc(
        &w,
        false,
        "Bearer tok",
        call("search_entries", json!({ "filter": "(cn=*Reyes*)" })),
        None,
    )
    .await;
    let r = &v["result"]["structuredContent"];
    assert_eq!(r["count"], 1);
    assert_eq!(r["entries"][0]["dn"], ALICE);
    assert!(
        r["entries"][0]["attributes"].get("userPassword").is_none(),
        "never a password"
    );
    let (_, v) = rpc(
        &w,
        false,
        "Bearer tok",
        call("search_entries", json!({ "filter": "(cn=" })),
        None,
    )
    .await;
    assert_eq!(
        v["result"]["isError"], true,
        "a bad filter is a tool error the model can fix"
    );

    let before = w.dir.store().head().unwrap();
    let (_, v) = rpc(
        &w,
        true,
        "Bearer tok",
        call(
            "modify_entry",
            json!({ "dn": ALICE, "replace": { "title": "Engineer" } }),
        ),
        None,
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    let (_, v) = rpc(
        &w,
        true,
        "Bearer tok",
        call(
            "get_entry",
            json!({ "dn": ALICE, "as_of": before.to_string() }),
        ),
        None,
    )
    .await;
    assert!(
        v["result"]["structuredContent"]["attributes"]
            .get("title")
            .is_none(),
        "as it was before"
    );
    let (_, v) = rpc(
        &w,
        true,
        "Bearer tok",
        call("entry_history", json!({ "dn": ALICE })),
        None,
    )
    .await;
    assert_eq!(
        v["result"]["structuredContent"]["changes"][0]["kind"], "modified",
        "newest first"
    );
    let (_, v) = rpc(
        &w,
        true,
        "Bearer tok",
        call("recent_changes", json!({ "limit": 2 })),
        None,
    )
    .await;
    assert_eq!(
        v["result"]["structuredContent"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // A user is bound by access rules: alice can't read the change feed or delete entries.
    let alice = basic("alice", "secret123");
    let (_, v) = rpc(&w, true, &alice, call("whoami", json!({})), None).await;
    assert_eq!(v["result"]["structuredContent"]["dn"], ALICE);
    let (_, v) = rpc(&w, true, &alice, call("recent_changes", json!({})), None).await;
    assert_eq!(v["result"]["isError"], true);
    let (_, v) = rpc(
        &w,
        true,
        &alice,
        call(
            "delete_entry",
            json!({ "dn": "ou=groups,dc=example,dc=org" }),
        ),
        None,
    )
    .await;
    assert_eq!(v["result"]["isError"], true);
    assert!(
        w.dir
            .store()
            .get("ou=groups,dc=example,dc=org")
            .unwrap()
            .is_some()
    );
}

/// HIGH-34 (GHSA-g898-9h32-wpw2): a filter on userPassword (any option) matches nothing through
/// the search tool, for a user and for the admin token, now and as of a past change.
#[tokio::test]
async fn search_filters_never_match_passwords_now_or_in_the_past() {
    let w = world();
    let then = w.dir.store().head().unwrap().to_string();
    let user = basic("alice", "secret123");
    for auth in ["Bearer tok", user.as_str()] {
        for f in [
            "(userPassword=*)",
            "(userPassword={*)",
            "(userPassword=secret123)",
            "(userPassword>={)",
            "(userPassword<={ZZZ)",
            "(&(uid=alice)(userPassword=*))",
            "(userPassword;x=*)",
        ] {
            for as_of in [None, Some(then.as_str())] {
                let mut args = json!({ "filter": f });
                if let Some(a) = as_of {
                    args["as_of"] = json!(a);
                }
                let (_, v) = rpc(&w, false, auth, call("search_entries", args), None).await;
                let r = &v["result"]["structuredContent"];
                assert_eq!(r["count"], 0, "{auth} {f} {as_of:?}: {v}");
            }
        }
    }
    let (_, v) = rpc(
        &w,
        false,
        &user,
        call("search_entries", json!({ "filter": "(uid=alice)" })),
        None,
    )
    .await;
    assert_eq!(v["result"]["structuredContent"]["count"], 1);
}
