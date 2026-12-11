//! JSON-RPC 2.0 over stdio (newline-delimited), speaking both MCP eras:
//!
//! * 2026-07-28: stateless. Clients call `server/discover` and send the
//!   protocol version in every request's `_meta`.
//! * 2024-11-05 .. 2025-11-25: `initialize` handshake followed by
//!   `notifications/initialized`.
//!
//! stdout carries only protocol messages; logs go to stderr.

use crate::tools::Tools;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

pub const LATEST: &str = "2026-07-28";
/// Newest version that still uses the `initialize` handshake.
pub const LATEST_LEGACY: &str = "2025-11-25";
pub const SUPPORTED: [&str; 5] = [LATEST, "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const META_VERSION: &str = "/_meta/io.modelcontextprotocol~1protocolVersion";
const UNSUPPORTED_VERSION: i64 = -32022;

pub const INSTRUCTIONS: &str = "Lumacut is a local video editor. Workflow: \
1) create_project (or open_project) with a .lcp path; every edit is saved to that file immediately and the Lumacut app, if it has the file open, reloads it live. \
2) import_media adds video/image/audio files (appended to the main track by default). \
3) Decorate with add_text (24 styles such as neon, lower_third, typewriter), add_effect (45 effects: on one clip, or as an effect layer over everything below), set_transition (44 transitions, set on the incoming clip), add_element (animated lower thirds, charts, counters, callouts, markers, backgrounds; edit with update_element), add_sound_effect (22 built-in sounds such as whoosh, impact, pop), apply_lut (12 colour looks or a .cube file), adjust_color, update_clip, add_keyframe (any property incl. colour, volume and effect intensity, with ease or bezier curves; remove_keyframe). \
4) Look at the result with render_frame or render_contact_sheet before exporting. \
5) export_video renders an MP4 (or MOV/WebM/GIF/MP3/WAV). \
list_catalog lists every effect, transition, text style, animation, filter, LUT, element, sound and font. Times are seconds on the timeline; positions are fractions of the canvas from its centre (x: -0.5 left edge .. 0.5 right edge, y: -0.5 top .. 0.5 bottom).";

pub fn server_info() -> Value {
    json!({
        "name": "lumacut",
        "title": "Lumacut Video Editor",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Edit, preview and export videos with the Lumacut editor"
    })
}

pub struct Server {
    tools: Tools,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Self { tools: Tools::new() }
    }

    /// Handle one message; returns the response to send, if any.
    pub fn handle(&mut self, msg: Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) else {
            // A response from the client (we send no requests) or garbage.
            let is_response = msg.get("result").is_some() || msg.get("error").is_some();
            return match (id, is_response) {
                (Some(id), false) => Some(error(id, -32600, "Invalid Request", None)),
                _ => None,
            };
        };
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        // Notifications (initialized, cancelled, ...) need no reply.
        let id = id?;

        let requested = params.pointer(META_VERSION).and_then(Value::as_str);
        if let Some(v) = requested {
            if !SUPPORTED.contains(&v) {
                return Some(error(
                    id,
                    UNSUPPORTED_VERSION,
                    &format!("Unsupported protocol version: {v}"),
                    Some(json!({ "supported": SUPPORTED, "requested": v })),
                ));
            }
        }
        let modern = requested == Some(LATEST);

        let result = match method.as_str() {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(LATEST_LEGACY);
                let version = if SUPPORTED.contains(&asked) { asked } else { LATEST_LEGACY };
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }))
            }
            "server/discover" => Ok(json!({
                "resultType": "complete",
                "supportedVersions": SUPPORTED,
                "capabilities": { "tools": { "listChanged": false } },
                "instructions": INSTRUCTIONS,
                "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
            })),
            "ping" | "logging/setLevel" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": crate::tools::definitions() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                if !crate::tools::exists(&name) {
                    Err((-32602, format!("Unknown tool: {name}")))
                } else {
                    Ok(self.tools.call(&name, &args))
                }
            }
            // Capabilities we do not declare, answered empty for lenient clients.
            "resources/list" => Ok(json!({ "resources": [] })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        Some(match result {
            Ok(mut r) => {
                if modern && method != "server/discover" {
                    if let Some(o) = r.as_object_mut() {
                        o.insert("resultType".into(), json!("complete"));
                    }
                }
                json!({ "jsonrpc": "2.0", "id": id, "result": r })
            }
            Err((code, m)) => error(id, code, &m, None),
        })
    }
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut e = json!({ "code": code, "message": message });
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": e })
}

/// Serve until stdin closes.
pub fn serve() {
    let mut server = Server::new();
    let stdin = std::io::stdin();
    let mut line = String::new();
    let mut input = stdin.lock();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(text) {
            Err(e) => Some(error(Value::Null, -32700, &format!("Parse error: {e}"), None)),
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.into_iter().filter_map(|m| server.handle(m)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => server.handle(msg),
        };
        if let Some(r) = reply {
            let mut out = std::io::stdout().lock();
            // serde_json never emits raw newlines inside a message.
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Server, v: Value) -> Value {
        s.handle(v).expect("reply")
    }

    #[test]
    fn legacy_handshake() {
        let mut s = Server::new();
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}));
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "lumacut");
        assert!(s.handle(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}));
        assert_eq!(r["result"]["protocolVersion"], LATEST_LEGACY);
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}));
        assert!(r["result"]["tools"].as_array().unwrap().len() >= 20);
        assert!(r["result"].get("resultType").is_none());
    }

    #[test]
    fn modern_discover_and_version_check() {
        let mut s = Server::new();
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":"a","method":"server/discover","params":{}}));
        assert_eq!(r["result"]["supportedVersions"][0], LATEST);
        assert_eq!(r["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "lumacut");
        let meta = json!({"io.modelcontextprotocol/protocolVersion": LATEST, "io.modelcontextprotocol/clientCapabilities": {}});
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":"b","method":"tools/list","params":{"_meta": meta}}));
        assert_eq!(r["result"]["resultType"], "complete");
        let r = call(
            &mut s,
            json!({"jsonrpc":"2.0","id":"c","method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2030-01-01"}}}),
        );
        assert_eq!(r["error"]["code"], UNSUPPORTED_VERSION);
        assert_eq!(r["error"]["data"]["requested"], "2030-01-01");
    }

    #[test]
    fn errors() {
        let mut s = Server::new();
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":1,"method":"nope"}));
        assert_eq!(r["error"]["code"], -32601);
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"nope"}}));
        assert_eq!(r["error"]["code"], -32602);
        // Tool failures are results with isError, not protocol errors.
        let r = call(&mut s, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_project","arguments":{}}}));
        assert_eq!(r["result"]["isError"], true);
    }
}
