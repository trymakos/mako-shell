//! `mako-ctl` - NDJSON client for controlling the running `mako-shell` Dock.

use std::io::BufReader;
use std::time::Duration;

use interprocess::local_socket::{GenericNamespaced, ToNsName, prelude::*};
use shell_domain::{DockDisplays, DockHideMode, ThemePreference};
use shell_ipc::{Request, Response, default_pipe_name, read_message, write_message};

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("mako-ctl: {error}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return Ok(0);
    }
    let request = parse_request(&args)?;
    let pipe_name = default_pipe_name();
    let name = pipe_name
        .as_str()
        .to_ns_name::<GenericNamespaced>()
        .map_err(|error| format!("control pipe name: {error}"))?;
    let stream = LocalSocketStream::connect(name)
        .map_err(|error| format!("connect to {}: {error} (is mako-shell running?)", pipe_name))?;
    let _ = stream.set_recv_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_send_timeout(Some(Duration::from_secs(10)));
    let mut writer = &stream;
    write_message(&mut writer, &request).map_err(|error| format!("write request: {error}"))?;
    let mut reader = BufReader::new(&stream);
    let reply: Response = read_message(&mut reader)
        .map_err(|error| format!("read reply: {error}"))?
        .ok_or_else(|| "the shell closed the control pipe without a reply".to_owned())?;
    let text = serde_json::to_string_pretty(&reply).map_err(|error| error.to_string())?;
    println!("{text}");
    Ok(if reply.ok { 0 } else { 1 })
}

fn parse_request(args: &[String]) -> Result<Request, String> {
    match args[0].as_str() {
        "ping" => Ok(Request::Ping),
        "status" => Ok(Request::Status),
        "refresh" => Ok(Request::Refresh),
        "quit" => Ok(Request::Quit),
        "theme" => match args.get(1) {
            None => Ok(Request::ThemeGet),
            Some(mode) if mode == "get" => Ok(Request::ThemeGet),
            Some(mode) => ThemePreference::parse(mode)
                .map(|mode| Request::ThemeSet { mode })
                .ok_or_else(|| format!("unknown theme '{mode}' (system, light, dark)")),
        },
        "hide" => {
            let mode = args
                .get(1)
                .ok_or_else(|| "hide needs a mode (never, always, when-covered)".to_owned())?;
            DockHideMode::parse(mode)
                .map(|mode| Request::HideSet { mode })
                .ok_or_else(|| format!("unknown hide mode '{mode}' (never, always, when-covered)"))
        }
        "magnification" => match args.get(1).map(String::as_str) {
            Some("on" | "true" | "1") => Ok(Request::MagnificationSet { enabled: true }),
            Some("off" | "false" | "0") => Ok(Request::MagnificationSet { enabled: false }),
            _ => Err("magnification needs on|off".to_owned()),
        },
        "displays" => {
            let val = args
                .get(1)
                .ok_or_else(|| "displays needs main|all".to_owned())?;
            DockDisplays::parse(val)
                .map(|displays| Request::DisplaysSet { displays })
                .ok_or_else(|| format!("unknown displays '{val}' (main, all)"))
        }
        "settings" => match args.get(1).map(String::as_str) {
            Some("open") | None => Ok(Request::SettingsOpen),
            Some(other) => Err(format!("unknown settings command '{other}' (open)")),
        },
        other => Err(format!("unknown command '{other}' (try --help)")),
    }
}

fn print_help() {
    println!(
        "mako-ctl {} - control mako-shell Dock",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("USAGE:");
    println!("  mako-ctl status");
    println!("  mako-ctl ping");
    println!("  mako-ctl theme [get|system|light|dark]");
    println!("  mako-ctl hide never|always|when-covered");
    println!("  mako-ctl magnification on|off");
    println!("  mako-ctl displays main|all");
    println!("  mako-ctl settings open");
    println!("  mako-ctl refresh");
    println!("  mako-ctl quit");
}
