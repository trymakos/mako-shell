//! `mako-shell` entry point for the first extracted Dock slice.
//!
//! This binary contains no `unsafe` and no Win32 calls: it parses CLI options,
//! starts the Windows compositor host and serves the NDJSON control pipe.

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, ToNsName, prelude::*};
use shell_compositor_win::{DockHandle, DockHost, DockOptions, log};
use shell_domain::{BackdropPreference, ThemePreference};
use shell_ipc::{Request, Response, default_pipe_name, read_message, write_message};

#[derive(Debug)]
struct Args {
    theme: ThemePreference,
    tier: BackdropPreference,
    settings_exe: Option<PathBuf>,
    help: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            tier: BackdropPreference::Auto,
            settings_exe: None,
            help: false,
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("mako-shell: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    if args.help {
        print_help();
        return Ok(());
    }
    let pipe_name = default_pipe_name();
    let name = pipe_name
        .as_str()
        .to_ns_name::<GenericNamespaced>()
        .map_err(|error| format!("control pipe name: {error}"))?;
    // Bind first: this is the single-instance guard for the Dock slice.
    let listener = ListenerOptions::new()
        .name(name)
        .create_sync()
        .map_err(|error| format!("bind control pipe {pipe_name}: {error}"))?;
    let options = DockOptions {
        initial_theme: args.theme,
        tier: args.tier,
        settings_exe: args.settings_exe,
    };
    let host = DockHost::spawn(options)?;
    let handle = host.handle();
    let ready = match handle.wait_ready(Duration::from_secs(25)) {
        Ok(status) => status,
        Err(error) => {
            let _ = handle.quit(Duration::from_secs(2));
            return Err(error);
        }
    };
    eprintln!(
        "mako-shell: ready pid={} tier={} theme={} dark={} canvas={}x{} pill={}x{} dpi={} pipe={}",
        ready.pid,
        ready.tier,
        ready.theme.label(),
        ready.dark,
        ready.canvas.width,
        ready.canvas.height,
        ready.surface.width,
        ready.surface.height,
        ready.dpi,
        pipe_name
    );
    let shutdown = Arc::new((Mutex::new(false), Condvar::new()));
    let server_handle = handle.clone();
    let server_shutdown = Arc::clone(&shutdown);
    let server_pipe = pipe_name.clone();
    let _server = std::thread::Builder::new()
        .name("mako-shell-ipc".to_owned())
        .spawn(move || {
            serve(listener, server_handle, server_pipe, server_shutdown);
        })
        .map_err(|error| format!("spawn IPC server: {error}"))?;
    log(&format!("ipc: listening on {pipe_name}"));
    let joined = host.join();
    wait_shutdown(&shutdown, Duration::from_secs(3));
    let status = handle.status();
    if !status.ready {
        return Err(status
            .last_error
            .unwrap_or_else(|| "Dock exited before becoming ready".to_owned()));
    }
    joined?;
    log("ui: exited cleanly");
    Ok(())
}

fn wait_shutdown(shutdown: &Arc<(Mutex<bool>, Condvar)>, timeout: Duration) {
    let (lock, cv) = &**shutdown;
    let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = cv.wait_timeout_while(guard, timeout, |done| !*done);
}

fn serve(
    listener: LocalSocketListener,
    handle: DockHandle,
    pipe_name: String,
    shutdown: Arc<(Mutex<bool>, Condvar)>,
) {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                log(&format!("ipc: accept failed: {error}"));
                continue;
            }
        };
        let quit = serve_one(stream, &handle, &pipe_name);
        if quit {
            break;
        }
    }
    let (lock, cv) = &*shutdown;
    *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
    cv.notify_all();
    log("ipc: server stopped");
}

fn serve_one(stream: LocalSocketStream, handle: &DockHandle, pipe_name: &str) -> bool {
    let mut reader = BufReader::new(&stream);
    let (reply, quit) = match read_message::<Request, _>(&mut reader) {
        Ok(Some(request)) => {
            log(&format!("ipc: request {request:?}"));
            handle_request(handle, request)
        }
        Ok(None) => (Response::error("empty request"), false),
        Err(error) => (Response::error(format!("invalid request: {error}")), false),
    };
    let mut writer = &stream;
    if let Err(error) = write_message(&mut writer, &reply) {
        log(&format!("ipc: reply failed on {pipe_name}: {error}"));
    }
    quit
}

fn handle_request(handle: &DockHandle, request: Request) -> (Response, bool) {
    match request {
        Request::Ping => (Response::message("pong"), false),
        Request::Status => (Response::status(handle.status()), false),
        Request::ThemeGet => (Response::theme(handle.status().theme), false),
        Request::ThemeSet { mode } => match handle.set_theme(mode) {
            Ok(status) => (Response::status(status), false),
            Err(error) => (Response::error(error), false),
        },
        Request::SettingsOpen => match handle.open_settings() {
            Ok(detail) => (Response::message(detail), false),
            Err(error) => (Response::error(error), false),
        },
        Request::Refresh => match handle.refresh() {
            Ok(status) => (Response::status(status), false),
            Err(error) => (Response::error(error), false),
        },
        Request::Quit => match handle.quit(Duration::from_secs(5)) {
            Ok(()) => (Response::message("quit"), true),
            Err(error) => (Response::error(error), false),
        },
    }
}

fn parse_args<I: Iterator<Item = String>>(mut args: I) -> Result<Args, String> {
    let mut parsed = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => parsed.help = true,
            "--theme" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--theme needs a value".to_owned())?;
                parsed.theme = ThemePreference::parse(&value)
                    .ok_or_else(|| format!("unknown theme '{value}' (system, light, dark)"))?;
            }
            "--tier" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--tier needs a value".to_owned())?;
                parsed.tier = BackdropPreference::parse(&value).ok_or_else(|| {
                    format!("unknown tier '{value}' (auto, dwm, dxgi, wallpaper)")
                })?;
            }
            "--settings-exe" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--settings-exe needs a path".to_owned())?;
                parsed.settings_exe = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
    }
    Ok(parsed)
}

fn print_help() {
    println!(
        "mako-shell {} - extracted Dock slice",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("USAGE:");
    println!("  mako-shell [--theme system|light|dark] [--tier auto|dwm|dxgi|wallpaper]");
    println!("             [--settings-exe PATH]");
    println!();
    println!("  --theme    initial appearance preference (default: system)");
    println!("  --tier     backdrop capture tier; auto uses DWM -> DXGI -> wallpaper");
    println!("  --settings-exe  path to mako-settings.exe for the Settings icon");
    println!();
    println!("CONTROL (see mako-ctl --help):");
    println!("  status, theme [system|light|dark], settings open, refresh (recapture), quit, ping");
    println!("  control pipe: {}", default_pipe_name());
}
