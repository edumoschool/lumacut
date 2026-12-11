//! Drive the real binary over stdio, as an MCP client would.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

struct Client {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    id: u64,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lumacut-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn server");
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, out, id: 0 }
    }
    fn send(&mut self, v: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params }));
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).expect("one JSON message per line");
        assert_eq!(v["id"], self.id);
        v
    }
}

#[test]
fn legacy_and_modern_sessions_over_stdio() {
    let mut c = Client::start();
    let r = c.request("initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let tools = c.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for want in ["create_project", "add_text", "add_effect", "set_transition", "render_frame", "export_video"] {
        assert!(names.contains(&want), "missing {want}");
    }

    let dir = std::env::temp_dir().join(format!("lumacut-mcp-stdio-{}", std::process::id()));
    let path = dir.join("p.lcp");
    let meta = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28" });
    let r = c.request("tools/call", json!({ "name": "create_project", "arguments": { "path": path, "overwrite": true }, "_meta": meta }));
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["resultType"], "complete");
    let r = c.request("tools/call", json!({ "name": "add_text", "arguments": { "text": "Hi", "style": "glitch" } }));
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert!(path.is_file());

    // A batch, and a parse error, must not kill the server.
    c.send(&json!([{ "jsonrpc": "2.0", "id": 100, "method": "ping" }, { "jsonrpc": "2.0", "method": "notifications/cancelled" }]));
    let mut line = String::new();
    c.out.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()[0]["id"], 100);
    writeln!(c.child.stdin.as_mut().unwrap(), "{{not json").unwrap();
    line.clear();
    c.out.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["error"]["code"], -32700);

    // Exit cleanly when the client closes stdin.
    drop(c.child.stdin.take());
    let status = c.child.wait().unwrap();
    assert!(status.success());
    std::fs::remove_dir_all(&dir).ok();
}
