//! `lumacut-mcp`: a Model Context Protocol server that lets AI assistants
//! (Claude Desktop, Claude Code, Antigravity, ...) build and render Lumacut
//! video projects.
//!
//! ```text
//! lumacut-mcp                      serve MCP over stdio (what clients launch)
//! lumacut-mcp setup <client>       register with claude-desktop | claude-code | antigravity
//! lumacut-mcp setup <client> --print   show the config without writing it
//! lumacut-mcp --version
//! ```

mod b64;
mod protocol;
mod setup;
mod tools;

use std::io::IsTerminal;

fn usage() {
    eprintln!(
        "lumacut-mcp {ver} - Lumacut video editor MCP server

USAGE:
    lumacut-mcp                          Serve MCP over stdio (launched by an MCP client)
    lumacut-mcp setup <client> [--print] Register this server with an MCP client
    lumacut-mcp --version

CLIENTS:
    claude-desktop   %APPDATA%\\Claude\\claude_desktop_config.json
    claude-code      ~/.claude.json (user scope, via the `claude` CLI when available)
    antigravity      ~/.gemini/config/mcp_config.json

--print shows the configuration snippet instead of writing it.",
        ver = env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") => {
            if std::io::stdin().is_terminal() {
                eprintln!(
                    "lumacut-mcp is an MCP server: it is started by an AI client, not by hand.\n\
                     Run `lumacut-mcp setup claude-desktop` (or claude-code / antigravity) to register it.\n\
                     Waiting for JSON-RPC on stdin (Ctrl+C to quit)..."
                );
            }
            protocol::serve();
        }
        Some("setup") => std::process::exit(setup::run(&args[1..])),
        Some("--version" | "-V" | "version") => println!("lumacut-mcp {}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h" | "help") => usage(),
        Some(other) => {
            eprintln!("unknown command `{other}`\n");
            usage();
            std::process::exit(2);
        }
    }
}
