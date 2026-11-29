//! The tools an assistant can call. Each runs on `Directory` as the caller, so access rules
//! apply; none of them knows about JSON-RPC or HTTP.

use serde_json::{Map, Value, json};
use talaan_core::{AsOf, DirError, Directory, Entry, Filter, Modification, Principal, Scope};

const DEFAULT_LIMIT: u64 = 50;
const MAX_LIMIT: u64 = 500;

/// A tool failed in a way the assistant should see and can act on (MCP `isError`).
pub type Outcome = Result<Value, String>;

pub fn list(allow_writes: bool) -> Value {
    let read = json!({ "readOnlyHint": true, "openWorldHint": false });
    let as_of = json!({ "type": "string", "description": "Optional: read the directory as it was at this change number (e.g. \"42\") or time (e.g. \"2026-11-30T14:00:00Z\")." });
    let dn = json!({ "type": "string", "description": "Distinguished name, e.g. uid=alice,ou=people,dc=example,dc=org" });
    let mut tools = vec![
        json!({
            "name": "search_entries",
            "title": "Search the directory",
            "description": "Find entries with an LDAP filter, e.g. (uid=alice), (mail=*@example.org), (&(objectClass=person)(cn=*Reyes*)). Returns DNs and attributes. Passwords are never returned.",
            "inputSchema": { "type": "object", "properties": {
                "filter": { "type": "string", "description": "RFC 4515 LDAP filter" },
                "base": { "type": "string", "description": "Where to search below; defaults to the directory root" },
                "attributes": { "type": "array", "items": { "type": "string" }, "description": "Attributes to return; default all" },
                "as_of": as_of,
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "description": "Maximum entries (default 50)" }
            }, "required": ["filter"], "additionalProperties": false },
            "annotations": read
        }),
        json!({
            "name": "get_entry",
            "title": "Read one entry",
            "description": "Read one entry by DN, with its server-kept attributes (timestamps, entryUUID, memberOf). Optionally as it was in the past.",
            "inputSchema": { "type": "object", "properties": { "dn": dn, "as_of": as_of }, "required": ["dn"], "additionalProperties": false },
            "annotations": read
        }),
        json!({
            "name": "entry_history",
            "title": "History of one entry",
            "description": "Every recorded change to one entry, newest first: change number, time, who made it, the kind of change and the entry's state after it. Use a change number with get_entry's as_of to see it then.",
            "inputSchema": { "type": "object", "properties": { "dn": dn,
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT } }, "required": ["dn"], "additionalProperties": false },
            "annotations": read
        }),
        json!({
            "name": "recent_changes",
            "title": "Recent changes",
            "description": "The latest changes to the whole directory, newest first (administrators only). Secrets are removed.",
            "inputSchema": { "type": "object", "properties": {
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "description": "How many (default 20)" } }, "additionalProperties": false },
            "annotations": read
        }),
        json!({
            "name": "whoami",
            "title": "Who am I",
            "description": "The identity these tools run as, and whether changes are enabled.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": read
        }),
    ];
    if allow_writes {
        let attrs = json!({ "type": "object", "description": "Attribute name to a value or a list of values", "additionalProperties": { "anyOf": [ { "type": "string" }, { "type": "array", "items": { "type": "string" } } ] } });
        tools.extend([
            json!({
                "name": "add_entry",
                "title": "Add an entry",
                "description": "Create an entry. Include objectClass and the attributes its schema requires (e.g. inetOrgPerson needs cn and sn).",
                "inputSchema": { "type": "object", "properties": { "dn": dn, "attributes": attrs }, "required": ["dn", "attributes"], "additionalProperties": false },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false }
            }),
            json!({
                "name": "modify_entry",
                "title": "Change an entry",
                "description": "Set attributes to exactly the given values (replace) and/or remove attributes entirely (delete). Other attributes stay as they are.",
                "inputSchema": { "type": "object", "properties": { "dn": dn, "replace": attrs,
                    "delete": { "type": "array", "items": { "type": "string" }, "description": "Attribute names to remove" } },
                    "required": ["dn"], "additionalProperties": false },
                "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true }
            }),
            json!({
                "name": "delete_entry",
                "title": "Delete an entry",
                "description": "Delete an entry that has nothing under it. Its history stays and can be read with entry_history.",
                "inputSchema": { "type": "object", "properties": { "dn": dn }, "required": ["dn"], "additionalProperties": false },
                "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true }
            }),
            json!({
                "name": "unlock_account",
                "title": "Unlock an account",
                "description": "Clear a lock set after too many failed logins.",
                "inputSchema": { "type": "object", "properties": { "dn": dn }, "required": ["dn"], "additionalProperties": false },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true }
            }),
        ]);
    }
    json!({ "tools": tools })
}

pub fn entry_json(e: &Entry) -> Value {
    let e = e.redacted();
    let attrs: Map<String, Value> = e
        .attrs
        .values()
        .map(|a| (a.name.clone(), json!(a.values)))
        .collect();
    json!({ "dn": e.dn, "attributes": attrs })
}

fn s<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
}

fn need<'a>(args: &'a Value, k: &str) -> Result<&'a str, String> {
    s(args, k).ok_or_else(|| format!("`{k}` is required"))
}

fn limit(args: &Value, default: u64) -> usize {
    args.get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(default)
        .clamp(1, MAX_LIMIT) as usize
}

fn as_of(args: &Value) -> Result<Option<AsOf>, String> {
    match s(args, "as_of") {
        None => Ok(None),
        Some(v) => AsOf::parse(v).map(Some).ok_or_else(|| {
            format!("as_of \"{v}\" is neither a change number nor a time like 2026-11-30T14:00:00Z")
        }),
    }
}

/// Talaan's errors in words an assistant can act on.
pub fn explain(e: DirError) -> String {
    match e {
        DirError::NoSuchObject => "No entry at that DN.".into(),
        DirError::InsufficientAccess => "Not allowed for this identity.".into(),
        DirError::Referral(url) => {
            format!("This server is read-only in the cluster; make changes on the leader at {url}.")
        }
        DirError::Unavailable(m) => {
            format!("The directory can't take changes right now ({m}); try again in a few seconds.")
        }
        DirError::Throttled { retry_ms, .. } => {
            format!("Rate limited; try again in {} s.", retry_ms.div_ceil(1000))
        }
        other => other.to_string(),
    }
}

fn values(v: &Value) -> Result<Vec<String>, String> {
    match v {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(a) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "attribute values must be strings".to_string())
            })
            .collect(),
        _ => Err("attribute values must be a string or a list of strings".into()),
    }
}

fn attr_map(args: &Value, k: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Object(m)) => m.iter().map(|(n, v)| Ok((n.clone(), values(v)?))).collect(),
        Some(_) => Err(format!(
            "`{k}` must be an object of attribute names to values"
        )),
    }
}

pub fn call(
    dir: &Directory,
    who: &Principal,
    allow_writes: bool,
    name: &str,
    args: &Value,
) -> Outcome {
    let writes = [
        "add_entry",
        "modify_entry",
        "delete_entry",
        "unlock_account",
    ];
    if writes.contains(&name) && !allow_writes {
        return Err(
            "Changes are turned off on this server (set [mcp] allow_writes = true to enable)."
                .into(),
        );
    }
    let all = Filter::Present("objectclass".into());
    match name {
        "search_entries" => {
            let filter = talaan_core::domain::filter::parse(need(args, "filter")?)
                .map_err(|e| format!("That filter doesn't parse: {e}"))?;
            let base = s(args, "base").unwrap_or(dir.suffix()).to_string();
            let attrs: Vec<String> = args
                .get("attributes")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let n = limit(args, DEFAULT_LIMIT);
            let found = dir
                .search(who, &base, Scope::Sub, &filter, &attrs, as_of(args)?)
                .map_err(explain)?;
            let total = found.len();
            let entries: Vec<Value> = found.iter().take(n).map(entry_json).collect();
            Ok(
                json!({ "count": total, "returned": entries.len(), "truncated": total > n, "entries": entries }),
            )
        }
        "get_entry" => {
            let dn = need(args, "dn")?;
            let e = dir
                .search(
                    who,
                    dn,
                    Scope::Base,
                    &all,
                    &["*".into(), "+".into()],
                    as_of(args)?,
                )
                .map_err(explain)?
                .into_iter()
                .next()
                .ok_or("No entry at that DN.")?;
            Ok(entry_json(&e))
        }
        "entry_history" => {
            let evs = dir.history(who, need(args, "dn")?).map_err(explain)?;
            let n = limit(args, DEFAULT_LIMIT);
            Ok(json!({ "changes": evs.iter().rev().take(n).map(event_json).collect::<Vec<_>>() }))
        }
        "recent_changes" => {
            let n = limit(args, 20);
            let head = dir.store().head().map_err(|e| e.to_string())?;
            let evs = dir
                .events_after(who, head.saturating_sub(n as u64), n)
                .map_err(explain)?;
            Ok(
                json!({ "head": head, "changes": evs.iter().rev().map(event_json).collect::<Vec<_>>() }),
            )
        }
        "whoami" => Ok(json!({
            "dn": who.dn(),
            "admin": matches!(who, Principal::Admin(_)),
            "changes_enabled": allow_writes,
            "suffixes": dir.suffixes(),
        })),
        "add_entry" => {
            let mut e = Entry::new(need(args, "dn")?);
            let attrs = attr_map(args, "attributes")?;
            if attrs.is_empty() {
                return Err("`attributes` is required".into());
            }
            for (n, vs) in attrs {
                e.set(&n, vs);
            }
            let ev = dir.add(who, e).map_err(explain)?;
            Ok(json!({ "added": ev.dn, "change": ev.seq }))
        }
        "modify_entry" => {
            let dn = need(args, "dn")?;
            let mut mods: Vec<Modification> = attr_map(args, "replace")?
                .into_iter()
                .map(|(n, vs)| Modification::Replace(n, vs))
                .collect();
            if let Some(d) = args.get("delete").and_then(Value::as_array) {
                for n in d.iter().filter_map(Value::as_str) {
                    mods.push(Modification::Delete(n.to_string(), vec![]));
                }
            }
            if mods.is_empty() {
                return Err("Nothing to change: give `replace` and/or `delete`.".into());
            }
            let ev = dir.modify(who, dn, &mods).map_err(explain)?;
            Ok(json!({ "modified": ev.dn, "change": ev.seq }))
        }
        "delete_entry" => {
            let dn = need(args, "dn")?;
            dir.delete(who, dn).map_err(explain)?;
            Ok(json!({ "deleted": dn }))
        }
        "unlock_account" => {
            let dn = need(args, "dn")?;
            let ev = dir
                .modify(
                    who,
                    dn,
                    &[Modification::Delete(
                        talaan_core::LOCKED_UNTIL.into(),
                        vec![],
                    )],
                )
                .map_err(explain)?;
            Ok(json!({ "unlocked": ev.dn, "change": ev.seq }))
        }
        other => Err(format!("Unknown tool `{other}`.")),
    }
}

fn event_json(ev: &talaan_core::DirectoryEvent) -> Value {
    json!({
        "change": ev.seq,
        "at_ms": ev.at_ms,
        "by": ev.actor,
        "kind": ev.kind.as_str(),
        "dn": ev.dn,
        "from": ev.from,
        "after": ev.entry.as_ref().map(entry_json),
    })
}
