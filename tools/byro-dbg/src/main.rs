//! byro-dbg — standalone CLI debugger for ByroRedux.
//!
//! Connects to the engine's debug server over TCP. Default mode is
//! a line-oriented REPL; pass `--tui` for the ratatui live dashboard
//! (metrics, entities, loader, console) — Phase 3 of the debug-UI
//! plan.

mod display;
mod tui;

use byroredux_debug_protocol::{
    CLIENT_READ_TIMEOUT, DEFAULT_PORT, DebugRequest, DebugResponse, wire,
};
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::net::TcpStream;

fn main() {
    let host = std::env::var("BYRO_DEBUG_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = std::env::var("BYRO_DEBUG_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_PORT);

    let addr = format!("{}:{}", host, port);
    let tui_mode = std::env::args().any(|a| a == "--tui");

    eprintln!("Connecting to ByroRedux at {}...", addr);
    let stream = match TcpStream::connect(&addr) {
        Ok(s) => {
            eprintln!("Connected.\n");
            s
        }
        Err(e) => {
            eprintln!("Failed to connect: {}", e);
            eprintln!("Is the engine running with debug-server enabled?");
            std::process::exit(1);
        }
    };
    if let Err(e) = configure_read_timeout(&stream) {
        eprintln!("Failed to configure socket read timeout: {}", e);
        std::process::exit(1);
    }

    if tui_mode {
        if let Err(e) = tui::run(stream) {
            eprintln!("TUI exited with error: {}", e);
            std::process::exit(1);
        }
        return;
    }

    // Check for one-shot command mode: arguments after the port (or --) are the command
    let args: Vec<String> = std::env::args().skip(1).collect(); // skip binary name
    let mut one_shot_command = None;
    let mut arg_iter = args.iter().peekable();

    // Skip port argument if it's a number
    if let Some(first) = arg_iter.peek() {
        if first.parse::<u16>().is_ok() {
            arg_iter.next(); // consume port
        }
    }
    // Skip -- separator if present
    if arg_iter.peek().map(|s| s.as_str()) == Some("--") {
        arg_iter.next();
    }
    // Remaining args form the command
    if let Some(cmd) = arg_iter.next() {
        let mut command = cmd.clone();
        for rest in arg_iter {
            command.push(' ');
            command.push_str(rest);
        }
        one_shot_command = Some(command);
    }

    let mut stream = stream;

    // One-shot command mode: send command, print response, exit
    if let Some(command) = one_shot_command {
        let request = match prepare_request(&command) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        };

        if let Err(e) = wire::send(&mut stream, &request) {
            eprintln!("Send error: {}", e);
            std::process::exit(1);
        }

        match wire::decode::<DebugResponse>(&mut stream) {
            Ok(response) => display::print_response(&response),
            Err(e) => {
                eprintln!("Receive error: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    // Interactive REPL mode
    let mut stream = stream;
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    loop {
        print!("byro> ");
        stdout.flush().unwrap();

        let mut line = String::new();
        if stdin.lock().read_line(&mut line).unwrap() == 0 {
            break; // EOF
        }

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        // Client-side commands. Bare `quit` / `exit` / `q` close the
        // REPL same as the dotted forms — more discoverable than
        // requiring the user to know the `.` prefix. The dotted forms
        // stay supported in case a future command with the same name
        // ships on the engine side (#518 SIBLING).
        match line {
            ".quit" | ".exit" | ".q" | "quit" | "exit" | "q" => break,
            ".help" => {
                display::print_help();
                continue;
            }
            _ => {}
        }

        // Map shorthand commands to protocol requests
        let request = match prepare_request(line) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("{error}");
                continue;
            }
        };

        if let Err(e) = wire::send(&mut stream, &request) {
            eprintln!("Send error: {}", e);
            break;
        }

        match wire::decode::<DebugResponse>(&mut stream) {
            Ok(response) => display::print_response(&response),
            Err(e) => {
                eprintln!("Receive error: {}", e);
                break;
            }
        }
    }
}

fn prepare_request(line: &str) -> io::Result<DebugRequest> {
    if let Some(("input.replay", path)) = line.split_once(char::is_whitespace) {
        let path = path.trim();
        if !matches!(path, "" | "report" | "cancel") {
            let path = path
                .strip_prefix('"')
                .and_then(|path| path.strip_suffix('"'))
                .unwrap_or(path);
            let mut manifest = String::new();
            File::open(path)
                .and_then(|file| {
                    file.take(wire::MAX_REQUEST_SIZE as u64 + 1)
                        .read_to_string(&mut manifest)
                })
                .map_err(|error| {
                    io::Error::new(error.kind(), format!("input.replay: {path}: {error}"))
                })?;
            let request = DebugRequest::Eval {
                expr: format!("input.replay {manifest}"),
            };
            if wire::encode(&request)?.len() - size_of::<u32>() > wire::MAX_REQUEST_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "input.replay: manifest exceeds the debug request limit",
                ));
            }
            return Ok(request);
        }
    }
    Ok(parse_shorthand(line).unwrap_or_else(|| DebugRequest::Eval {
        expr: line.to_owned(),
    }))
}

/// Recognize shorthand commands that map to specific protocol requests.
fn parse_shorthand(input: &str) -> Option<DebugRequest> {
    let lower = input.to_ascii_lowercase();
    match lower.as_str() {
        "ping" => Some(DebugRequest::Ping),
        "stats" => Some(DebugRequest::Stats),
        "components" => Some(DebugRequest::ListComponents),
        "systems" => Some(DebugRequest::ListSystems),
        "screenshot" => Some(DebugRequest::Screenshot { path: None }),
        _ => {
            if lower.starts_with("screenshot ") {
                let path = input["screenshot".len()..].trim().to_string();
                return Some(DebugRequest::Screenshot {
                    path: if path.is_empty() { None } else { Some(path) },
                });
            }
            if lower.starts_with("entities") {
                let arg = input["entities".len()..].trim();
                let component = if arg.is_empty() {
                    None
                } else {
                    // Strip optional parens: "entities(Transform)" or "entities Transform"
                    let arg = arg.trim_start_matches('(').trim_end_matches(')').trim();
                    Some(arg.to_string())
                };
                Some(DebugRequest::ListEntities { component })
            } else if lower.starts_with("skin ") || lower.starts_with("skin(") {
                // `skin <id>` — InspectSkinnedMesh dump (#841 spike-artifact
                // diagnostic). Dumps per-bone bind / world / palette matrices
                // in one round-trip so an external probe can diff against the
                // M29 standalone working baseline.
                let arg = input["skin".len()..].trim();
                let arg = arg.trim_start_matches('(').trim_end_matches(')').trim();
                arg.parse::<u32>()
                    .ok()
                    .map(|entity| DebugRequest::InspectSkinnedMesh { entity })
            } else if lower == "inspect" {
                // Bare `inspect` dumps the currently-picked ref (SelectedRef
                // resource, set via the `prid <id>` console command).
                Some(DebugRequest::Inspect { entity: None })
            } else if lower.starts_with("inspect ") || lower.starts_with("inspect(") {
                // `inspect <id>` overrides the picked ref for a one-shot dump.
                let arg = input["inspect".len()..].trim();
                let arg = arg.trim_start_matches('(').trim_end_matches(')').trim();
                if arg.is_empty() {
                    Some(DebugRequest::Inspect { entity: None })
                } else {
                    arg.parse::<u32>().ok().map(|entity| DebugRequest::Inspect {
                        entity: Some(entity),
                    })
                }
            } else if lower.starts_with("getcomponent ") || lower.starts_with("getcomponent(") {
                // `getcomponent <entity> <component>` — get a specific component on an entity.
                let arg = input["getcomponent".len()..].trim();
                let arg = arg.trim_start_matches('(').trim_end_matches(')').trim();
                let parts: Vec<&str> = arg.split_whitespace().collect();
                if parts.len() == 2 {
                    parts[0].parse::<u32>().ok().map(|entity| DebugRequest::GetComponent {
                        entity,
                        component: parts[1].to_string(),
                    })
                } else {
                    None
                }
            } else {
                None
            }
        }
    }
}

/// #5140 — the client read timeout must sit ABOVE the server's
/// `COMMAND_RESPONSE_TIMEOUT` (30 s) so a slow answer arrives as the
/// server's own timeout error instead of the client dying with
/// `WouldBlock` mid-wait. One shared pair of constants in
/// `debug-protocol` keeps the two sides ordered.
fn configure_read_timeout(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_shorthand_requests() {
        assert!(matches!(parse_shorthand("ping"), Some(DebugRequest::Ping)));
        assert!(matches!(
            parse_shorthand("STATS"),
            Some(DebugRequest::Stats)
        ));
        assert!(
            matches!(parse_shorthand("entities Transform"), Some(DebugRequest::ListEntities { component: Some(name) }) if name == "Transform")
        );
        assert!(parse_shorthand("unknown command").is_none());
    }

    #[test]
    fn read_timeout_exceeds_the_server_response_timeout() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        configure_read_timeout(&client).unwrap();
        let read = client.read_timeout().unwrap();
        assert_eq!(read, Some(CLIENT_READ_TIMEOUT));
        assert!(
            read > Some(byroredux_debug_protocol::COMMAND_RESPONSE_TIMEOUT),
            "the client read timeout must outrun the server's response \
             timeout, or 10–30 s answers kill the client first (#5140)"
        );
    }
}
