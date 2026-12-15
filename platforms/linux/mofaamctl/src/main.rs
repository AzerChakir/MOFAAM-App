//! mofaamctl: a small command-line client for mofaamd.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use mofaam_core::api::{
    methods, ApiError, BlocklistView, ChallengeResult, ListBlocklistsResult, Request, Response,
    StatsResult, StatusResult,
};
use mofaam_core::domain::LockLevel;
use mofaam_core::domain::Target;
use mofaam_core::text::format_duration;
use serde_json::{json, Value};

const DEFAULT_SOCKET: &str = "/run/mofaam.sock";

const USAGE: &str = "\
Usage: mofaamctl [--socket PATH] <command>

Commands:
  status
  start --blocklist NAME --minutes N [--lock off|friction|locked]
        [--block DOMAIN]...   (adds DOMAIN and its subdomains to the list)
        [--category NAME]...  (adds a category: adult, gambling or social;
                               adult also turns on SafeSearch)
  stop [--response TEXT]
  emergency-exit [--response TEXT]
  lists                 (blocklists and their rules, with rule numbers)
  add --blocklist NAME (--domain D | --category C | --url PATTERN)
      [--exception] [--always-on]
  remove RULE_NUMBER    (refused while the list's session is at friction or locked)
  stats [--days N]

Without --response, stop and emergency-exit show the text to type and
read your answer from the keyboard.";

/// Exit codes: 0 done, 1 refused by the daemon, 2 usage or connection error.
enum Fail {
    Refused(ApiError),
    Usage(String),
    Io(String),
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail::Refused(e)) => {
            eprintln!("{}", e.message);
            ExitCode::from(1)
        }
        Err(Fail::Usage(m)) => {
            if !m.is_empty() {
                eprintln!("mofaamctl: {m}");
            }
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(Fail::Io(m)) => {
            eprintln!("mofaamctl: {m}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), Fail> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let socket = take_opt(&mut args, "--socket")?.unwrap_or_else(|| DEFAULT_SOCKET.into());
    if args.is_empty() {
        return Err(Fail::Usage(String::new()));
    }
    let cmd = args.remove(0);
    let mut client = Client::connect(&socket)?;
    match cmd.as_str() {
        "status" => {
            no_extra(&args)?;
            status(&mut client)
        }
        "start" => {
            let blocklist = take_opt(&mut args, "--blocklist")?
                .ok_or_else(|| Fail::Usage("start needs --blocklist".into()))?;
            let minutes: u64 = take_opt(&mut args, "--minutes")?
                .ok_or_else(|| Fail::Usage("start needs --minutes".into()))?
                .parse()
                .map_err(|_| Fail::Usage("--minutes must be a whole number".into()))?;
            let lock = match take_opt(&mut args, "--lock")? {
                None => LockLevel::Off,
                Some(l) => LockLevel::parse(&l)
                    .ok_or_else(|| Fail::Usage("--lock must be off, friction or locked".into()))?,
            };
            let mut domains = Vec::new();
            while let Some(d) = take_opt(&mut args, "--block")? {
                domains.push(d);
            }
            let mut categories = Vec::new();
            while let Some(c) = take_opt(&mut args, "--category")? {
                categories.push(c);
            }
            no_extra(&args)?;
            client.call(
                methods::START_SESSION,
                json!({ "blocklist": blocklist, "duration_minutes": minutes, "lock_level": lock,
                        "block_domains": domains, "block_categories": categories }),
            )?;
            println!("Session started. Good luck with your focus time.");
            status(&mut client)
        }
        "stop" => {
            let response = take_opt(&mut args, "--response")?;
            no_extra(&args)?;
            challenge_flow(&mut client, methods::STOP_SESSION, response)
        }
        "emergency-exit" => {
            let response = take_opt(&mut args, "--response")?;
            no_extra(&args)?;
            challenge_flow(&mut client, methods::REQUEST_EMERGENCY_EXIT, response)
        }
        "lists" => {
            no_extra(&args)?;
            let v = client.call(methods::LIST_BLOCKLISTS, Value::Null)?;
            let r: ListBlocklistsResult =
                serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad reply: {e}")))?;
            if r.blocklists.is_empty() {
                println!("No blocklists yet.");
            }
            for l in &r.blocklists {
                print_list(l);
            }
            println!("Categories: {}", r.categories.join(", "));
            Ok(())
        }
        "add" => {
            let blocklist = take_opt(&mut args, "--blocklist")?
                .ok_or_else(|| Fail::Usage("add needs --blocklist".into()))?;
            let exception = take_flag(&mut args, "--exception");
            let always_on = take_flag(&mut args, "--always-on");
            let target = match (
                take_opt(&mut args, "--domain")?,
                take_opt(&mut args, "--category")?,
                take_opt(&mut args, "--url")?,
            ) {
                (Some(d), None, None) => Target::Domain(d),
                (None, Some(c), None) => Target::Category(c),
                (None, None, Some(u)) => Target::UrlPattern(u),
                _ => {
                    return Err(Fail::Usage(
                        "add needs exactly one of --domain, --category or --url".into(),
                    ))
                }
            };
            no_extra(&args)?;
            let mut p = json!({ "blocklist": blocklist, "target": target, "exception": exception });
            if always_on {
                p["kind"] = json!("always_on");
            }
            let v = client.call(methods::ADD_RULE, p)?;
            let l: BlocklistView =
                serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad reply: {e}")))?;
            print_list(&l);
            Ok(())
        }
        "remove" => {
            let id: i64 = args
                .first()
                .and_then(|a| a.parse().ok())
                .ok_or_else(|| Fail::Usage("remove needs a rule number (see `lists`)".into()))?;
            args.remove(0);
            no_extra(&args)?;
            let v = client.call(methods::REMOVE_RULE, json!({ "rule_id": id }))?;
            let l: BlocklistView =
                serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad reply: {e}")))?;
            println!("Rule removed.");
            print_list(&l);
            Ok(())
        }
        "stats" => {
            let days: u32 = match take_opt(&mut args, "--days")? {
                None => 7,
                Some(d) => d
                    .parse()
                    .map_err(|_| Fail::Usage("--days must be a whole number".into()))?,
            };
            no_extra(&args)?;
            let v = client.call(methods::STATS, json!({ "days": days }))?;
            let r: StatsResult =
                serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad reply: {e}")))?;
            for d in r.days {
                println!(
                    "{}  focus {:>8}  blocked {}",
                    d.date,
                    format_duration(d.focus_s),
                    d.blocked
                );
            }
            Ok(())
        }
        other => Err(Fail::Usage(format!("unknown command: {other}"))),
    }
}

fn status(client: &mut Client) -> Result<(), Fail> {
    let v = client.call(methods::STATUS, Value::Null)?;
    let st: StatusResult =
        serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad status reply: {e}")))?;
    match st.session {
        None => println!("No session running."),
        Some(s) => {
            println!(
                "Session \"{}\" · lock: {} · {} left",
                s.blocklist,
                s.lock_level.as_str(),
                format_duration(s.remaining_s)
            );
            if let Some(w) = s.emergency_exit_wait_s {
                if w > 0 {
                    println!(
                        "Emergency exit requested. The final step opens in {}.",
                        format_duration(w)
                    );
                } else {
                    println!("Emergency exit requested. Run `mofaamctl emergency-exit` to finish.");
                }
            }
        }
    }
    Ok(())
}

fn challenge_flow(client: &mut Client, method: &str, response: Option<String>) -> Result<(), Fail> {
    let mut response = response;
    loop {
        let v = client.call(method, json!({ "response": response }))?;
        let r: ChallengeResult =
            serde_json::from_value(v).map_err(|e| Fail::Io(format!("bad reply: {e}")))?;
        match r {
            ChallengeResult::Ended => {
                println!("The session has ended.");
                return Ok(());
            }
            ChallengeResult::Waiting { remaining_s } => {
                println!(
                    "Emergency exit started. Take a breath: come back in {} and run this command again.",
                    format_duration(remaining_s)
                );
                return Ok(());
            }
            ChallengeResult::Challenge { text } => {
                if response.is_some() {
                    // Answered with --response but the daemon wants a fresh
                    // challenge; don't loop forever.
                    println!("Type this text exactly:\n\n{text}\n");
                    return Err(Fail::Refused(ApiError::new(
                        "wrong_challenge",
                        "Run the command again with this text.",
                    )));
                }
                println!("To continue, type this text exactly, then press Enter:\n\n{text}\n");
                let mut line = String::new();
                let n = std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| Fail::Io(e.to_string()))?;
                let typed = line.trim_end_matches(['\r', '\n']);
                if n == 0 || typed.is_empty() {
                    println!("Nothing typed. The session keeps running.");
                    return Ok(());
                }
                response = Some(typed.to_string());
            }
        }
    }
}

struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    fn connect(path: &str) -> Result<Self, Fail> {
        let s = UnixStream::connect(path).map_err(|e| {
            Fail::Io(format!(
                "can't reach the MOFAAM daemon at {path} ({e}). Is mofaamd running?"
            ))
        })?;
        let writer = s.try_clone().map_err(|e| Fail::Io(e.to_string()))?;
        Ok(Self {
            reader: BufReader::new(s),
            writer,
            next_id: 1,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, Fail> {
        let req = Request {
            id: json!(self.next_id),
            method: method.into(),
            params,
        };
        self.next_id += 1;
        let mut line = serde_json::to_string(&req).map_err(|e| Fail::Io(e.to_string()))?;
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .map_err(|e| Fail::Io(e.to_string()))?;
        let mut reply = String::new();
        self.reader
            .read_line(&mut reply)
            .map_err(|e| Fail::Io(e.to_string()))?;
        let resp: Response = serde_json::from_str(&reply)
            .map_err(|e| Fail::Io(format!("bad reply from daemon: {e}")))?;
        match (resp.result, resp.error) {
            (_, Some(e)) => Err(Fail::Refused(e)),
            (Some(v), None) => Ok(v),
            (None, None) => Ok(Value::Null),
        }
    }
}

fn print_list(l: &BlocklistView) {
    let lock = match l.session_lock {
        Some(lv) => format!(" · session running, lock: {}", lv.as_str()),
        None => String::new(),
    };
    println!("{} ({}){lock}", l.list.name, l.list.kind.as_str());
    if l.list.rules.is_empty() {
        println!("  (no rules)");
    }
    for r in &l.list.rules {
        println!(
            "  #{:<4} {}{} {}",
            r.id.unwrap_or_default(),
            if r.exception { "allow " } else { "block " },
            r.target.type_name(),
            r.target.display_value()
        );
    }
}

fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|a| a == name) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn take_opt(args: &mut Vec<String>, name: &str) -> Result<Option<String>, Fail> {
    let Some(i) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if i + 1 >= args.len() {
        return Err(Fail::Usage(format!("{name} needs a value")));
    }
    let v = args.remove(i + 1);
    args.remove(i);
    Ok(Some(v))
}

fn no_extra(args: &[String]) -> Result<(), Fail> {
    match args.first() {
        None => Ok(()),
        Some(a) => Err(Fail::Usage(format!("unexpected argument: {a}"))),
    }
}
