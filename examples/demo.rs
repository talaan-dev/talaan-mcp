//! A throwaway directory with MCP on http://127.0.0.1:8098/mcp (token "demo-token"; changes on).
//! `cargo run --example demo`, then e.g. `claude mcp add --transport http talaan-demo
//! http://127.0.0.1:8098/mcp --header "Authorization: Bearer demo-token"`.

use std::sync::Arc;
use talaan_core::{Directory, Entry, Principal};

#[tokio::main]
async fn main() {
    let tmp = tempfile::tempdir().unwrap();
    let store = talaan_store_redb::RedbStore::open(&tmp.path().join("demo.redb")).unwrap();
    let suffix = "dc=example,dc=org";
    let dir = Arc::new(
        Directory::new(
            Arc::new(store),
            vec![],
            suffix,
            "cn=admin,dc=example,dc=org",
            "adminpw",
        )
        .unwrap()
        .with_api_token(Some("demo-token".into())),
    );
    dir.bootstrap(&[suffix.to_string()]).unwrap();
    let root = Principal::Admin("cn=admin,dc=example,dc=org".into());
    for (uid, cn) in [
        ("alice", "Alice Reyes"),
        ("bong", "Bong Dizon"),
        ("carmen", "Carmen Lim"),
    ] {
        let sn = cn.split(' ').next_back().unwrap();
        let mail = format!("{uid}@example.org");
        dir.add(
            &root,
            Entry::new(format!("uid={uid},ou=people,{suffix}"))
                .with("objectClass", &["top", "inetOrgPerson"])
                .with("uid", &[uid])
                .with("cn", &[cn])
                .with("sn", &[sn])
                .with("mail", &[&mail]),
        )
        .unwrap();
    }
    let app = talaan_mcp::router(dir, talaan_mcp::McpConfig { allow_writes: true });
    let l = tokio::net::TcpListener::bind("127.0.0.1:8098")
        .await
        .unwrap();
    println!("http://127.0.0.1:8098/mcp  (Authorization: Bearer demo-token)");
    axum::serve(l, app).await.unwrap();
}
