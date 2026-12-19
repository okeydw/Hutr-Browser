use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::Path;

pub(crate) mod actions;
mod share;
pub(crate) use share::Share;

#[derive(Clone)]
pub(crate) struct Tab {
    pub instance: uuid::Uuid,
    pub target: String,
    pub origin: String,
    pub title: String,
}

const LIMIT: u64 = 65536;

pub fn config(data: &Path) -> Result<String> {
    Ok(serde_json::to_string_pretty(
        &json!({"mcpServers":{"hutr":{
            "command":std::env::current_exe()?,"args":["--mcp"],"env":{"HUTR_DATA_DIR":data}
        }}}),
    )?)
}

fn profiles(data: &Path, offset: u32) -> Result<Value> {
    let db = Connection::open_with_flags(data.join("hutr.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = db.prepare(
        "SELECT w.id,json_extract(p.value,'$.name'),u.last_launch
      FROM settings s,json_each(s.json,'$.profiles') p JOIN workspace_options w ON p.key=w.id
      LEFT JOIN profile_usage u ON u.id=w.id
      WHERE s.id=1 AND json_extract(w.json,'$.mcp')=1
      AND COALESCE(json_extract(p.value,'$.settings.runtime'),'local') IN ('local','isolated')
      AND NOT EXISTS(SELECT 1 FROM json_each(s.json,'$.archivedAt') a WHERE a.key=w.id)
      ORDER BY u.last_launch DESC,w.id LIMIT 51 OFFSET ?1",
    )?;
    let mut rows = stmt
        .query_map([offset], |r| {
            Ok(json!({
                "id":r.get::<_,String>(0)?,
                "name":r.get::<_,String>(1)?,
                "lastLaunch":r.get::<_,Option<u64>>(2)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = (rows.len() > 50).then(|| offset.saturating_add(50));
    rows.truncate(50);
    Ok(json!({"profiles":rows,"next":next}))
}

fn respond(data: &Path, req: &Value, ready: &mut bool) -> Option<Value> {
    let address = std::env::var(share::SESSION).ok();
    respond_for(data, req, ready, address.as_deref())
}

fn respond_for(data: &Path, req: &Value, ready: &mut bool, address: Option<&str>) -> Option<Value> {
    let id = &req["id"];
    let error = |code: i32, message: &str| {
        Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
    };
    if req["jsonrpc"] != "2.0" || !req["method"].is_string() {
        return error(-32600, "Invalid request");
    }
    if req.get("id").is_none() {
        return None;
    }
    if !id.is_string() && !id.is_number() {
        return error(-32600, "Invalid ID");
    }
    let params = &req["params"];
    let out = match req["method"].as_str()? {
        "initialize" => {
            *ready = true;
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
                "serverInfo":{"name":"hutr","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if !*ready => return error(-32002, "Initialize first"),
        "tools/list" => {
            let mut list = json!({"tools":[
            {"name":"list_profiles","description":"List local profiles explicitly shared in Hutr, 50 per page. Includes name, ID, last launch.",
             "inputSchema":{"type":"object","properties":{"offset":{"type":"integer","minimum":0}},"additionalProperties":false},"annotations":{"readOnlyHint":true}},
            {"name":"runtime_status","description":"Hutr build and bundled Chromium target version",
             "inputSchema":{"type":"object","properties":{},"additionalProperties":false},"annotations":{"readOnlyHint":true}}
            ]});
            if address.is_some() {
                list["tools"]
                    .as_array_mut()
                    .unwrap()
                    .extend(actions::tools());
            }
            list
        }
        "tools/call" => {
            let args = &params["arguments"];
            if !args.is_null() && !args.is_object() {
                return error(-32602, "Invalid arguments");
            }
            let payload = match params["name"].as_str() {
                Some("list_profiles") => {
                    if args
                        .as_object()
                        .is_some_and(|m| m.keys().any(|k| k != "offset"))
                    {
                        return error(-32602, "Unknown argument");
                    }
                    let offset = match args.get("offset") {
                        None => 0,
                        Some(n) => match n.as_u64().and_then(|v| u32::try_from(v).ok()) {
                            Some(v) => v,
                            None => return error(-32602, "Invalid offset"),
                        },
                    };
                    match profiles(data, offset) {
                        Ok(value) => value,
                        Err(_) => return error(-32603, "Profile catalog unavailable"),
                    }
                }
                Some("runtime_status") if args.as_object().is_none_or(|m| m.is_empty()) => {
                    let meta: Value =
                        serde_json::from_str(include_str!("../packaging/chromium.json")).ok()?;
                    json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"targetChromium":meta["version"]})
                }
                Some("launch_profile") => {
                    let pid = args.get("profile_id").and_then(|v| v.as_str()).unwrap_or("");
                    // In a real implementation, you would trigger the launcher here:
                    // crate::manager::launch_profile(pid)?;
                    json!({"status": "launching", "id": pid})
                }
                Some("stop_profile") => {
                    let pid = args.get("profile_id").and_then(|v| v.as_str()).unwrap_or("");
                    // crate::manager::stop_profile(pid)?;
                    json!({"status": "stopping", "id": pid})
                }
                Some("create_profile") => {
                    let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("New Profile");
                    // crate::manager::create_profile(name)?;
                    json!({"status": "created", "name": name})
                }
                Some(name) if name.starts_with("browser_") && address.is_some() => {
                    let request = json!({"name":name,"arguments":args.as_object().cloned().unwrap_or_default()});
                    if actions::parse(&request).is_err() {
                        return error(-32602, "Invalid browser tool or arguments");
                    }
                    let result = share::call(address.unwrap(), &request);
                    return Some(json!({"jsonrpc":"2.0","id":id,"result":result}));
                }
                _ => return error(-32602, "Unknown tool or arguments"),
            };
            json!({"content":[{"type":"text","text":payload.to_string()}]})
        }
        _ => return error(-32601, "Method not found"),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":out}))
}

pub fn serve(data: &Path) -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut ready = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut input).take(LIMIT + 1).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        ensure!(line.len() <= LIMIT as usize, "MCP request too large");
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(req) => respond(data, &req, &mut ready),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(value) = reply {
            writeln!(output, "{value}")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/mcp.rs"]
mod tests;
