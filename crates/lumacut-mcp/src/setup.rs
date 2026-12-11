//! `lumacut-mcp setup <client>`: register this server with an MCP client by
//! merging an entry into the client's JSON config (other entries are kept,
//! the previous file is backed up next to it).

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const NAME: &str = "lumacut";

#[derive(Clone, Copy, PartialEq)]
enum Client {
    ClaudeDesktop,
    ClaudeCode,
    Antigravity,
}

impl Client {
    fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().replace(['_', ' '], "-").as_str() {
            "claude-desktop" | "claude" | "desktop" => Some(Client::ClaudeDesktop),
            "claude-code" | "code" | "cc" => Some(Client::ClaudeCode),
            "antigravity" | "agy" | "gemini" => Some(Client::Antigravity),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Client::ClaudeDesktop => "Claude Desktop",
            Client::ClaudeCode => "Claude Code",
            Client::Antigravity => "Antigravity",
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Config files to update for a client (existing ones first).
fn config_paths(client: Client) -> Vec<PathBuf> {
    let mut v = Vec::new();
    match client {
        Client::ClaudeDesktop => {
            if let Some(appdata) = std::env::var_os("APPDATA") {
                v.push(Path::new(&appdata).join("Claude").join("claude_desktop_config.json"));
            }
            // The Microsoft Store build keeps its config in a virtualised folder.
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                if let Ok(rd) = std::fs::read_dir(Path::new(&local).join("Packages")) {
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().starts_with("Claude_") {
                            let p = e.path().join("LocalCache").join("Roaming").join("Claude");
                            if p.is_dir() {
                                v.push(p.join("claude_desktop_config.json"));
                            }
                        }
                    }
                }
            }
            if cfg!(target_os = "macos") {
                if let Some(h) = home() {
                    v.push(h.join("Library/Application Support/Claude/claude_desktop_config.json"));
                }
            }
        }
        Client::ClaudeCode => {
            if let Some(h) = home() {
                v.push(h.join(".claude.json"));
            }
        }
        Client::Antigravity => {
            if let Some(h) = home() {
                v.push(h.join(".gemini").join("config").join("mcp_config.json"));
            }
        }
    }
    v
}

fn server_entry(exe: &Path) -> Value {
    json!({ "command": exe.to_string_lossy(), "args": [], "env": {} })
}

/// Merge our entry into `mcpServers` of the JSON file at `path`.
fn merge_into(path: &Path, entry: &Value) -> Result<String, String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(s) if !s.trim().is_empty() => Some(s),
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut root: Value = match &existing {
        Some(s) => serde_json::from_str(s.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("{} is not valid JSON ({e}); fix or remove it first, nothing was changed", path.display()))?,
        None => json!({}),
    };
    let obj = root.as_object_mut().ok_or_else(|| format!("{} does not contain a JSON object", path.display()))?;
    let servers = obj.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let servers = servers.as_object_mut().ok_or_else(|| format!("`mcpServers` in {} is not an object", path.display()))?;
    let action = if servers.get(NAME) == Some(entry) {
        return Ok(format!("{} already up to date", path.display()));
    } else if servers.contains_key(NAME) {
        "updated"
    } else {
        "added"
    };
    servers.insert(NAME.into(), entry.clone());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let mut backup_note = String::new();
    if let Some(old) = &existing {
        let bak = path.with_extension("json.bak-lumacut");
        std::fs::write(&bak, old).map_err(|e| format!("cannot write backup {}: {e}", bak.display()))?;
        backup_note = format!(" (backup: {})", bak.display());
    }
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp-lumacut");
    std::fs::write(&tmp, text + "\n").map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    Ok(format!("{action} `{NAME}` in {}{backup_note}", path.display()))
}

/// Remove our entry from `path`, but only if it launches `exe` (so an
/// uninstall never removes a registration pointing at another copy).
fn remove_from(path: &Path, exe: &Path) -> Result<Option<String>, String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(None) };
    let mut root: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) else { return Ok(None) };
    let ours = servers
        .get(NAME)
        .and_then(|e| e.get("command"))
        .and_then(Value::as_str)
        .map(|c| Path::new(c).eq(exe) || c.eq_ignore_ascii_case(&exe.to_string_lossy()))
        .unwrap_or(false);
    if !ours {
        return Ok(None);
    }
    servers.remove(NAME);
    let out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    std::fs::write(path, out + "\n").map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(Some(format!("removed `{NAME}` from {}", path.display())))
}

fn claude_cli() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

pub fn run(args: &[String]) -> i32 {
    let mut client = None;
    let mut print_only = false;
    let mut remove = false;
    let mut config_override = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--print" | "-p" => print_only = true,
            "--remove" | "--uninstall" => remove = true,
            "--config" => config_override = it.next().map(PathBuf::from),
            other => match Client::parse(other) {
                Some(c) => client = Some(c),
                None => {
                    eprintln!("unknown client `{other}`: use claude-desktop, claude-code or antigravity");
                    return 2;
                }
            },
        }
    }
    let Some(client) = client else {
        eprintln!("usage: lumacut-mcp setup <claude-desktop|claude-code|antigravity> [--print | --remove] [--config <file>]");
        return 2;
    };
    let exe = match std::env::current_exe().and_then(|p| p.canonicalize()) {
        Ok(p) => PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\")),
        Err(e) => {
            eprintln!("cannot locate this executable: {e}");
            return 1;
        }
    };
    let entry = server_entry(&exe);

    if remove {
        let targets = config_override.map(|p| vec![p]).unwrap_or_else(|| config_paths(client));
        let mut any = false;
        for t in targets {
            match remove_from(&t, &exe) {
                Ok(Some(msg)) => {
                    println!("{msg}");
                    any = true;
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            }
        }
        if !any {
            println!("{} has no `{NAME}` entry for this executable; nothing to remove.", client.label());
        }
        return 0;
    }

    if print_only {
        let snippet = json!({ "mcpServers": { NAME: entry } });
        println!("{}", serde_json::to_string_pretty(&snippet).unwrap_or_default());
        match client {
            Client::ClaudeCode => {
                println!("\nOr: claude mcp add --scope user {NAME} -- \"{}\"", exe.display());
            }
            Client::Antigravity => {
                println!("\nOr: agy mcp add {NAME} -- \"{}\"", exe.display());
            }
            Client::ClaudeDesktop => {}
        }
        if config_override.is_none() {
            for p in config_paths(client) {
                println!("Config file: {}", p.display());
            }
        }
        return 0;
    }

    // Claude Code: prefer its own CLI, which handles scopes and file locking.
    if client == Client::ClaudeCode && config_override.is_none() {
        if let Some(cli) = claude_cli() {
            let _ = Command::new(&cli).args(["mcp", "remove", "--scope", "user", NAME]).output();
            let out = Command::new(&cli).args(["mcp", "add", "--scope", "user", NAME, "--"]).arg(&exe).output();
            match out {
                Ok(o) if o.status.success() => {
                    println!("Registered `{NAME}` with Claude Code (user scope). Check with: claude mcp list");
                    return 0;
                }
                Ok(o) => eprintln!("`claude mcp add` failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
                Err(e) => eprintln!("could not run {}: {e}", cli.display()),
            }
            eprintln!("Falling back to editing the config file directly.");
        }
    }

    let targets = match config_override {
        Some(p) => vec![p],
        None => {
            let all = config_paths(client);
            let existing: Vec<PathBuf> = all.iter().filter(|p| p.is_file()).cloned().collect();
            if existing.is_empty() {
                all.into_iter().take(1).collect()
            } else {
                existing
            }
        }
    };
    if targets.is_empty() {
        eprintln!("could not determine the {} config location; use --print and add it by hand", client.label());
        return 1;
    }
    let mut failed = false;
    for t in targets {
        match merge_into(&t, &entry) {
            Ok(msg) => println!("{msg}"),
            Err(e) => {
                eprintln!("{e}");
                failed = true;
            }
        }
    }
    if failed {
        return 1;
    }
    match client {
        Client::ClaudeDesktop => println!("Restart Claude Desktop (quit it from the tray) to load the Lumacut tools."),
        Client::ClaudeCode => println!("Start a new Claude Code session to load the Lumacut tools (check with /mcp)."),
        Client::Antigravity => println!("In Antigravity open Agent > MCP Servers > Refresh (or restart it) to load the Lumacut tools."),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_keeps_other_servers_and_backs_up() {
        let dir = std::env::temp_dir().join(format!("lumacut-setup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("cfg.json");
        std::fs::write(&cfg, r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}}}"#).unwrap();
        let entry = server_entry(Path::new("C:/L/lumacut-mcp.exe"));
        assert!(merge_into(&cfg, &entry).unwrap().starts_with("added"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["lumacut"]["command"], "C:/L/lumacut-mcp.exe");
        assert!(cfg.with_extension("json.bak-lumacut").is_file());
        assert!(merge_into(&cfg, &entry).unwrap().contains("up to date"));
        // Never clobber a file we cannot parse.
        std::fs::write(&cfg, "{ broken").unwrap();
        assert!(merge_into(&cfg, &entry).is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "{ broken");
        // Remove only when the entry launches the same executable.
        std::fs::write(&cfg, r#"{"mcpServers":{"lumacut":{"command":"C:/other/lumacut-mcp.exe"},"other":{}}}"#).unwrap();
        assert_eq!(remove_from(&cfg, Path::new("C:/L/lumacut-mcp.exe")).unwrap(), None);
        std::fs::write(&cfg, r#"{"mcpServers":{"lumacut":{"command":"C:/L/lumacut-mcp.exe"},"other":{}}}"#).unwrap();
        assert!(remove_from(&cfg, Path::new("C:/L/lumacut-mcp.exe")).unwrap().is_some());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert!(v["mcpServers"].get("lumacut").is_none() && v["mcpServers"].get("other").is_some());
        // Missing file: created.
        let fresh = dir.join("sub").join("new.json");
        assert!(merge_into(&fresh, &entry).unwrap().starts_with("added"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
