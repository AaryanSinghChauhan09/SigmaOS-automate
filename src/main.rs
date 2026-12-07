//! SigmaOS-automate — automation-rule CLI.
//!
//! Commands (state at --file PATH or $XDG_DATA_HOME/sigmaos/automate.json):
//!   add <name> --trigger startup|file:<path>|every:<sec>|event:<name>
//!        [--priority N] [--action cmd:<shell>]... [--action notify:<title>:<body>]
//!        [--action env:<K>:<V>] [--disable]
//!   list | remove <name> | enable <name> | disable <name>
//!   fire startup|file:<path>|every:<sec>|event:<name>   history | clear

use sigmaos_automate::{Action, AutomateEngine, AutomationRule, Trigger};
use std::path::PathBuf;
use std::process::ExitCode;

fn state_path() -> PathBuf {
    std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("sigmaos/automate.json")
}

fn load(path: &PathBuf) -> AutomateEngine {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|_| AutomateEngine::load_from(path).ok())
        .unwrap_or_default()
}

fn parse_trigger(s: &str) -> Option<Trigger> {
    if s == "startup" {
        return Some(Trigger::Startup);
    }
    if let Some(p) = s.strip_prefix("file:") {
        return Some(Trigger::FileModified(p.to_string()));
    }
    if let Some(sec) = s.strip_prefix("every:") {
        return sec.parse().ok().map(Trigger::PeriodicIntervalSec);
    }
    if let Some(e) = s.strip_prefix("event:") {
        return Some(Trigger::CustomEvent(e.to_string()));
    }
    None
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = state_path();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--file" && i + 1 < args.len() {
            path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    if rest.is_empty() {
        eprintln!(
            "usage: automate [--file PATH] add|list|remove|enable|disable|fire|history|clear ..."
        );
        return ExitCode::from(2);
    }
    let fail = |e: String| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    };
    let mut eng = load(&path);
    let persist = |e: &AutomateEngine| -> Result<(), String> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        e.save_to(&path).map_err(|e| e.to_string())
    };
    let cmd = rest[0].as_str();
    let code = match cmd {
        "add" => {
            let Some(name) = rest.get(1) else {
                return ExitCode::from(2);
            };
            let mut trigger = None;
            let mut priority = 0;
            let mut actions = Vec::new();
            let mut enabled = true;
            let mut j = 2;
            while j < rest.len() {
                match rest[j].as_str() {
                    "--trigger" => {
                        if let Some(t) = rest.get(j + 1).and_then(|s| parse_trigger(s)) {
                            trigger = Some(t);
                        }
                        j += 2;
                    }
                    "--priority" => {
                        if let Some(p) = rest.get(j + 1).and_then(|s| s.parse().ok()) {
                            priority = p;
                        }
                        j += 2;
                    }
                    "--action" => {
                        if let Some(a) = rest.get(j + 1) {
                            if let Some(c) = a.strip_prefix("cmd:") {
                                let mut it = c.splitn(2, ':');
                                let command = it.next().unwrap_or("").to_string();
                                let argstr = it.next().unwrap_or("");
                                actions.push(Action::RunCommand {
                                    command,
                                    args: argstr.split_whitespace().map(String::from).collect(),
                                });
                            } else if let Some(n) = a.strip_prefix("notify:") {
                                let mut it = n.splitn(2, ':');
                                actions.push(Action::DesktopNotification {
                                    title: it.next().unwrap_or("").to_string(),
                                    body: it.next().unwrap_or("").to_string(),
                                });
                            } else if let Some(v) = a.strip_prefix("env:") {
                                let mut it = v.splitn(2, ':');
                                actions.push(Action::SetEnvironment {
                                    key: it.next().unwrap_or("").to_string(),
                                    value: it.next().unwrap_or("").to_string(),
                                });
                            }
                        }
                        j += 2;
                    }
                    "--disable" => {
                        enabled = false;
                        j += 1;
                    }
                    _ => j += 1,
                }
            }
            let Some(t) = trigger else {
                return fail("--trigger required".into());
            };
            let mut rule = match AutomationRule::new(name, t) {
                Ok(r) => r,
                Err(e) => return fail(e.to_string()),
            };
            rule = match rule.with_priority(priority) {
                Ok(r) => r,
                Err(e) => return fail(e.to_string()),
            };
            rule.enabled = enabled;
            for a in actions {
                rule.add_action(a);
            }
            match eng.register_rule(rule) {
                Ok(()) => match persist(&eng) {
                    Ok(()) => {
                        println!("added rule {name}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                },
                Err(e) => fail(e.to_string()),
            }
        }
        "list" => {
            let mut rules: Vec<_> = eng.rules().collect();
            rules.sort_by(|a, b| a.name.cmp(&b.name));
            for r in rules {
                println!(
                    "{:<20} pri={:<4} {} {:?} actions={}",
                    r.name,
                    r.priority,
                    if r.enabled { "on " } else { "off" },
                    r.trigger,
                    r.actions.len()
                );
            }
            ExitCode::SUCCESS
        }
        "remove" => {
            let Some(name) = rest.get(1) else {
                return ExitCode::from(2);
            };
            // no remove API; rebuild engine without the rule
            let mut new_eng = AutomateEngine::new();
            let mut found = false;
            for r in eng.rules() {
                if r.name == *name {
                    found = true;
                    continue;
                }
                let mut nr = AutomationRule::new(&r.name, r.trigger.clone())
                    .unwrap_or_else(|_| AutomationRule::new("x", Trigger::Startup).unwrap());
                nr = nr.clone().with_priority(r.priority).unwrap_or(nr);
                nr.enabled = r.enabled;
                for a in &r.actions {
                    nr.actions.push(a.clone());
                }
                let _ = new_eng.register_rule(nr);
            }
            if !found {
                return fail(format!("rule '{name}' not found"));
            }
            eng = new_eng;
            match persist(&eng) {
                Ok(()) => {
                    println!("removed {name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "enable" | "disable" => {
            let Some(name) = rest.get(1) else {
                return ExitCode::from(2);
            };
            let mut new_eng = AutomateEngine::new();
            let mut found = false;
            for r in eng.rules() {
                let mut nr = AutomationRule::new(&r.name, r.trigger.clone())
                    .unwrap_or_else(|_| AutomationRule::new("x", Trigger::Startup).unwrap());
                nr = nr.clone().with_priority(r.priority).unwrap_or(nr);
                nr.enabled = if r.name == *name {
                    cmd == "enable"
                } else {
                    r.enabled
                };
                if r.name == *name {
                    found = true;
                }
                for a in &r.actions {
                    nr.actions.push(a.clone());
                }
                let _ = new_eng.register_rule(nr);
            }
            if !found {
                return fail(format!("rule '{name}' not found"));
            }
            eng = new_eng;
            match persist(&eng) {
                Ok(()) => {
                    println!("{cmd} {name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "fire" => {
            let Some(spec) = rest.get(1).and_then(|s| parse_trigger(s)) else {
                return fail("usage: fire startup|file:<path>|every:<sec>|event:<name>".into());
            };
            let fired = eng.trigger_event(&spec);
            match persist(&eng) {
                Ok(()) => {
                    for n in &fired {
                        println!("fired {n}");
                    }
                    if fired.is_empty() {
                        println!("(no matching rules)");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "history" => {
            for h in eng.history() {
                println!("{h}");
            }
            ExitCode::SUCCESS
        }
        "clear" => {
            eng = AutomateEngine::new();
            match persist(&eng) {
                Ok(()) => {
                    println!("cleared");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        _ => {
            eprintln!("unknown command: {cmd}");
            ExitCode::from(2)
        }
    };
    code
}
