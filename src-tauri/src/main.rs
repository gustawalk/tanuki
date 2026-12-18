#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::{
    io::{self, Read},
    process::ExitCode,
};
use tanuki_event::{Event, Kind, Message, normalize_hook};

fn main() -> ExitCode {
    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tanuki: {err}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] | ["palette"] | ["--background"] => {
            launch(args.first().is_some_and(|arg| arg == "palette"))?;
        }
        ["hook", source @ ("codex" | "claude")] => {
            let mut bytes = Vec::new();
            if io::stdin()
                .take(16 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .is_ok()
                && bytes.len() <= 16 * 1024 * 1024
                && let Some(event) = normalize_hook(source, &bytes)
            {
                let advisory_response = *source == "codex"
                    && matches!(event.kind, Kind::SubagentStopped | Kind::TurnCompleted);
                let _ = tanuki_lib::send(Message::Event(event));
                if advisory_response {
                    println!("{{}}");
                }
            }
        }
        ["emit", event, flags @ ..] => {
            let mut source = None;
            let mut session = None;
            let mut pairs = flags.chunks_exact(2);
            for pair in &mut pairs {
                match pair {
                    ["--source", value] if source.is_none() => source = Some(*value),
                    ["--session", value] if session.is_none() => session = Some(*value),
                    _ => {
                        return Err(
                            "Usage: tanuki emit <event> --source <source> --session <id>".into(),
                        );
                    }
                }
            }
            if !pairs.remainder().is_empty() {
                return Err("An emit option is missing its value".into());
            }
            let event = Event {
                source: source.ok_or("Missing --source")?.into(),
                session: session.ok_or("Missing --session")?.into(),
                kind: event.parse()?,
                project: std::env::current_dir()
                    .ok()
                    .map(|path| path.to_string_lossy().into_owned()),
                tool: None,
                tool_id: None,
                process: None,
                reply_preview: None,
                session_title: None,
                turn_id: None,
                agent_id: None,
            };
            if !event.valid() {
                return Err("Invalid event metadata".into());
            }
            tanuki_lib::send(Message::Event(event))?;
        }
        ["--help" | "-h"] => println!(
            "Tanuki\n\n  tanuki [palette|--background]\n  tanuki emit <event> --source <source> --session <id>\n  tanuki hook <codex|claude>"
        ),
        ["--version" | "-V"] => println!("tanuki {}", env!("CARGO_PKG_VERSION")),
        _ => return Err("Unknown arguments. See tanuki --help.".into()),
    }
    Ok(())
}

fn launch(show: bool) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // Configure WebKit before launching GTK or starting any application threads.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    tanuki_lib::start(show)
}
