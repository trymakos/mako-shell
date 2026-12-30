//! `mako-shell` entry point: multi-monitor Dock host + NDJSON control pipe.

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, ToNsName, prelude::*};
use shell_compositor_win::{DockHandle, DockHost, DockOptions, log};
use shell_domain::{BackdropPreference, DockDisplays, DockHideMode, ThemePreference};
use shell_ipc::{Request, Response, default_pipe_name, read_message, write_message};

#[derive(Debug)]
struct Args {
    theme: ThemePreference,
    tier: BackdropPreference,
    displays: DockDisplays,
    hide_mode: DockHideMode,
    magnification: bool,
    settings_exe: Option<PathBuf>,
    help: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            tier: BackdropPreference::Auto,
            displays: DockDisplays::All,
            hide_mode: DockHideMode::Never,
            magnification: true,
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
    let listener = ListenerOptions::new()
        .name(name)
        .create_sync()
        .map_err(|error| format!("bind control pipe {pipe_name}: {error}"))?;
    let options = DockOptions {
        initial_theme: args.theme,
        tier: args.tier,
        displays: args.displays,
        hide_mode: args.hide_mode,
        magnification: args.magnification,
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
        "mako-shell: ready pid={} docks={} apps={} tier={} theme={} hide={} mag={} pipe={}",
        ready.pid,
        ready.dock_count,
        ready.tracked_apps,
        ready.tier,
        ready.theme.label(),
        ready.hide_mode.label(),
        ready.magnification,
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
        Request::HideSet { mode } => match handle.set_hide_mode(mode) {
            Ok(status) => (Response::status(status), false),
            Err(error) => (Response::error(error), false),
        },
        Request::MagnificationSet { enabled } => match handle.set_magnification(enabled) {
            Ok(status) => (Response::status(status), false),
            Err(error) => (Response::error(error), false),
        },
        Request::DisplaysSet { displays } => match handle.set_displays(displays) {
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
                let v = args
                    .next()
                    .ok_or_else(|| "--theme needs a value".to_owned())?;
                parsed.theme = ThemePreference::parse(&v)
                    .ok_or_else(|| format!("unknown theme '{v}' (system, light, dark)"))?;
            }
            "--tier" => {
                let v = args
                    .next()
                    .ok_or_else(|| "--tier needs a value".to_owned())?;
                parsed.tier = BackdropPreference::parse(&v)
                    .ok_or_else(|| format!("unknown tier '{v}' (auto, dwm, dxgi, wallpaper)"))?;
            }
            "--displays" => {
                let v = args
                    .next()
                    .ok_or_else(|| "--displays needs a value".to_owned())?;
                parsed.displays = DockDisplays::parse(&v)
                    .ok_or_else(|| format!("unknown displays '{v}' (main, all)"))?;
            }
            "--hide" => {
                let v = args
                    .next()
                    .ok_or_else(|| "--hide needs a value".to_owned())?;
                parsed.hide_mode = DockHideMode::parse(&v).ok_or_else(|| {
                    format!("unknown hide mode '{v}' (never, always, when-covered)")
                })?;
            }
            "--no-magnification" => parsed.magnification = false,
            "--settings-exe" => {
                let v = args
                    .next()
                    .ok_or_else(|| "--settings-exe needs a path".to_owned())?;
                parsed.settings_exe = Some(PathBuf::from(v));
            }
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
    }
    Ok(parsed)
}

fn print_help() {
    println!("mako-shell {} - Mako v2 Dock", env!("CARGO_PKG_VERSION"));
    println!();
    println!("USAGE:");
    println!("  mako-shell [--theme system|light|dark] [--tier auto|dwm|dxgi|wallpaper]");
    println!("             [--displays main|all] [--hide never|always|when-covered]");
    println!("             [--no-magnification] [--settings-exe PATH]");
    println!();
    println!("CONTROL (see mako-ctl --help): {}", default_pipe_name());
}
