//! mofaamd: the MOFAAM Linux daemon.
//!
//! Hosts the session manager, owns the database and answers IPC on a Unix
//! socket. Milestone 2 adds website blocking: a local DNS filter and an
//! nftables table that redirects all DNS to it during a session.
//! Milestone 3 adds category lists, SafeSearch, DoH blocking and the
//! blocked-site IP set.

mod daemon;
mod dns;
mod enforce;
mod lists;
mod nft;
mod peer;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mofaam_core::api::{codes, ApiError, Request, Response};
use mofaam_core::clock::{Clock, SystemClock};
use mofaam_core::domain::session::SessionConfig;
use mofaam_core::domain::SessionState;
use mofaam_core::storage::{EventKind, Storage};
use serde_json::Value;

use daemon::{log, Daemon};
use dns::upstream::{parse_addr, Upstreams};
use dns::Filter;
use enforce::Enforcement;
use nft::Nft;

const DEFAULT_SOCKET: &str = "/run/mofaam.sock";
const DEFAULT_DB: &str = "/var/lib/mofaam/mofaam.db";
/// Not 5353: that is mDNS (Avahi listens on it).
const DEFAULT_DNS_PORT: u16 = 5390;
/// Progress is saved this often. A crash loses at most this much elapsed
/// time, which only makes a session last longer.
const SAVE_EVERY_S: u64 = 5;
/// Longest accepted request line.
const MAX_LINE: u64 = 64 * 1024;

const USAGE: &str = "\
Usage: mofaamd [--socket PATH] [--db PATH] [--dns-port N] [--upstream ADDR]...
               [--lists-dir DIR] [--no-nft]
       mofaamd --recover [--db PATH]
       mofaamd --check-locked [--db PATH]

  --socket PATH    Unix socket to listen on (default /run/mofaam.sock)
  --db PATH        SQLite database (default /var/lib/mofaam/mofaam.db)
  --dns-port N     Port of the local DNS filter on 127.0.0.1 and ::1 (default 5390)
  --upstream ADDR  DNS server to forward to, e.g. 1.1.1.1 or 10.0.0.1:53.
                   Repeatable. Default: the system's servers from resolv.conf.
  --lists-dir DIR  Category lists, one <category>.txt each
                   (default /var/lib/mofaam/categories)
  --no-nft         Development: run the DNS filter without the nftables
                   redirect. Needs no root and changes nothing on the system.
  --recover        Root recovery: end every running session, including
                   locked ones, record it in the event log, and exit.
  --check-locked   Exit 0 if a locked session is running (the package's
                   removal script uses it, R17), 1 if not. Changes nothing.";

struct Args {
    socket: PathBuf,
    db: PathBuf,
    recover: bool,
    check_locked: bool,
    dns_port: u16,
    upstreams: Vec<SocketAddr>,
    no_nft: bool,
    lists_dir: PathBuf,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        socket: DEFAULT_SOCKET.into(),
        db: DEFAULT_DB.into(),
        recover: false,
        check_locked: false,
        dns_port: DEFAULT_DNS_PORT,
        upstreams: Vec::new(),
        no_nft: false,
        lists_dir: lists::DEFAULT_DIR.into(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--socket" => args.socket = it.next().ok_or("--socket needs a path")?.into(),
            "--db" => args.db = it.next().ok_or("--db needs a path")?.into(),
            "--recover" => args.recover = true,
            "--check-locked" => args.check_locked = true,
            "--no-nft" => args.no_nft = true,
            "--lists-dir" => args.lists_dir = it.next().ok_or("--lists-dir needs a folder")?.into(),
            "--dns-port" => {
                args.dns_port = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|p| *p != 0)
                    .ok_or("--dns-port needs a port number")?
            }
            "--upstream" => {
                let v = it.next().ok_or("--upstream needs an address")?;
                args.upstreams
                    .push(parse_addr(&v).ok_or(format!("bad --upstream address: {v}"))?);
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("mofaamd: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.check_locked {
        return check_locked(&args.db);
    }
    let result = if args.recover {
        recover(&args.db)
    } else {
        serve(&args)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log(&e);
            ExitCode::FAILURE
        }
    }
}

fn open_storage(db: &Path) -> Result<Storage, String> {
    if let Some(dir) = db.parent() {
        if !dir.as_os_str().is_empty() && !dir.exists() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("chmod {}: {e}", dir.display()))?;
        }
    }
    let storage = Storage::open(db).map_err(|e| format!("open {}: {e}", db.display()))?;
    // Only the daemon's user (root in production) may read or edit it.
    std::fs::set_permissions(db, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod {}: {e}", db.display()))?;
    Ok(storage)
}

/// Root recovery path (N4). Works whether or not the daemon is running: a
/// running daemon notices within a few seconds and drops the session.
fn recover(db: &Path) -> Result<(), String> {
    if !db.exists() {
        println!("No database at {}. Nothing to recover.", db.display());
        return Ok(());
    }
    let storage = open_storage(db)?;
    let n = storage
        .end_running_sessions(SessionState::Recovered)
        .map_err(|e| e.to_string())?;
    storage
        .record_event(SystemClock::new().wall_unix(), EventKind::Recovery, None)
        .map_err(|e| e.to_string())?;
    println!("Ended {n} running session(s). This was recorded in the event log.");
    Ok(())
}

/// R17 check for the package's removal script. Reads the database only,
/// so it gives the same answer whether or not the daemon is running.
/// Exit 0: a locked session is running. 1: none. 2: the check failed.
fn check_locked(db: &Path) -> ExitCode {
    if !db.exists() {
        return ExitCode::from(1);
    }
    let session = Storage::open(db).and_then(|s| s.running_session());
    match session {
        Ok(Some(s)) if s.blocks_uninstall() => {
            println!(
                "A locked session is running ({} left).",
                mofaam_core::text::format_duration(s.remaining_s())
            );
            ExitCode::SUCCESS
        }
        Ok(_) => ExitCode::from(1),
        Err(e) => {
            eprintln!("mofaamd: can't read {}: {e}", db.display());
            ExitCode::from(2)
        }
    }
}

fn session_config() -> SessionConfig {
    #[allow(unused_mut)]
    let mut cfg = SessionConfig::default();
    // Development builds only: a shorter emergency-exit delay, so the
    // dev-run test script doesn't wait 30 minutes. Release builds ignore it.
    #[cfg(debug_assertions)]
    if let Some(s) = std::env::var("MOFAAM_DEV_EMERGENCY_DELAY_S")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        log(&format!("dev build: emergency exit delay set to {s} s"));
        cfg.emergency_delay_s = s;
    }
    cfg
}

fn serve(args: &Args) -> Result<(), String> {
    let storage = open_storage(&args.db)?;

    // Order matters for N3: the filter must answer before any redirect
    // can exist. Enforcement::sync checks it again before applying.
    let fixed = (!args.upstreams.is_empty()).then(|| args.upstreams.clone());
    let filter = Arc::new(Filter::new(Upstreams::new(fixed), !args.no_nft));
    lists::watch(args.lists_dir.clone(), Arc::clone(&filter.categories));
    filter.start(args.dns_port)?;
    let nft = if args.no_nft {
        log("--no-nft: DNS filter only, no redirect");
        None
    } else {
        Nft::remove_stale();
        Some(Nft::new(args.dns_port))
    };
    let enforce = Enforcement::new(filter, args.dns_port, nft);

    let daemon = Daemon::new(storage, session_config(), enforce).map_err(|e| e.to_string())?;
    let daemon = Arc::new(Mutex::new(daemon));
    // A session restored after a restart is enforced again at once.
    lock(&daemon).sync_enforcement();

    // A socket file left by a crashed daemon would make bind() fail.
    if args.socket.exists() {
        if UnixStream::connect(&args.socket).is_ok() {
            return Err(format!(
                "another mofaamd is already listening on {}",
                args.socket.display()
            ));
        }
        std::fs::remove_file(&args.socket)
            .map_err(|e| format!("remove stale {}: {e}", args.socket.display()))?;
    }
    let listener = UnixListener::bind(&args.socket)
        .map_err(|e| format!("bind {}: {e}", args.socket.display()))?;
    // Any local user may connect; the core decides what each request may do.
    std::fs::set_permissions(&args.socket, std::fs::Permissions::from_mode(0o666))
        .map_err(|e| format!("chmod {}: {e}", args.socket.display()))?;
    log(&format!("listening on {}", args.socket.display()));

    {
        let daemon = Arc::clone(&daemon);
        std::thread::spawn(move || {
            let mut n: u64 = 0;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                n += 1;
                let mut d = lock(&daemon);
                d.tick();
                if n.is_multiple_of(SAVE_EVERY_S) {
                    d.persist();
                }
            }
        });
    }

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let daemon = Arc::clone(&daemon);
                std::thread::spawn(move || handle_connection(stream, &daemon));
            }
            Err(e) => log(&format!("accept failed: {e}")),
        }
    }
    Ok(())
}

/// A panic in one thread must not wedge the daemon.
fn lock(d: &Mutex<Daemon>) -> std::sync::MutexGuard<'_, Daemon> {
    d.lock().unwrap_or_else(|p| p.into_inner())
}

fn handle_connection(stream: UnixStream, daemon: &Mutex<Daemon>) {
    let peer = match peer::peer_cred(&stream) {
        Ok(p) => p,
        Err(e) => {
            log(&format!("could not identify caller: {e}"));
            return;
        }
    };
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        match (&mut reader).take(MAX_LINE).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if !line.ends_with('\n') && line.len() as u64 >= MAX_LINE {
            let _ = send(
                &mut writer,
                &Response::from_result(
                    Value::Null,
                    Err(ApiError::new(codes::INVALID_REQUEST, "Request too long.")),
                ),
            );
            return;
        }
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(req) => lock(daemon).handle(req, peer),
            Err(e) => Response::from_result(
                Value::Null,
                Err(ApiError::new(
                    codes::INVALID_REQUEST,
                    format!("Invalid JSON request: {e}"),
                )),
            ),
        };
        if send(&mut writer, &response).is_err() {
            return;
        }
    }
}

fn send(w: &mut UnixStream, r: &Response) -> std::io::Result<()> {
    let mut s = serde_json::to_string(r).unwrap_or_default();
    s.push('\n');
    w.write_all(s.as_bytes())
}
