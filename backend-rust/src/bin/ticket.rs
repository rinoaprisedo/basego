//! Command `ticket` lets a Claude Code session read QC tickets from the admin
//! "Dev Tickets" menu and report progress back, over the bearer-token /dev-api.
//!
//! ```text
//! cargo run --bin ticket -- list [-status open,in_progress] [-platform Android] [-priority High] [-search text] [-all]
//! cargo run --bin ticket -- show 12
//! cargo run --bin ticket -- start 12 ["note"]
//! cargo run --bin ticket -- done 12 "what changed + how to test"   (or "-" to read the note from stdin)
//! cargo run --bin ticket -- ask 12 "question for QC"               (status need_info)
//! cargo run --bin ticket -- comment 12 "text"
//! ```
//!
//! Config: BASEGO_TICKET_API (e.g. http://localhost:8800/api/v1) and
//! BASEGO_TICKET_TOKEN, or the same keys in a gitignored .ticket.env at the repo
//! root. Tokens are created in admin Dev Tickets → Akses Claude.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::exit;
use std::time::Duration;

use chrono::{DateTime, Local};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ticket {
    number: u64,
    reported_on: String,
    platform: String,
    role: String,
    module: String,
    issue: String,
    steps: String,
    expected: String,
    attachments: Option<Vec<String>>,
    priority: String,
    category: String,
    status: String,
    dev_note: String,
    dev_by: String,
    reporter: String,
}

#[derive(Deserialize)]
struct Comment {
    #[serde(default)]
    author: String,
    #[serde(default)]
    body: String,
    created_at: DateTime<Local>,
}

struct Envelope {
    success: bool,
    message: String,
    data: Value,
    total: Option<i64>,
}

struct Api {
    url: String,
    token: String,
}

fn status_label(s: &str) -> &str {
    match s {
        "open" => "Open",
        "in_progress" => "In Progress",
        "need_info" => "Need Info",
        "done_dev" => "Done Dev",
        "deployed" => "Ready to Test",
        "closed" => "Closed",
        "reopen" => "Re Open",
        "on_hold" => "On Hold",
        _ => "",
    }
}

fn usage() -> ! {
    eprintln!("usage: ticket list|show|start|done|ask|comment … (see backend-rust/src/bin/ticket.rs)");
    exit(2);
}

fn fail(msg: impl AsRef<str>) -> ! {
    eprintln!("ticket: {}", msg.as_ref());
    exit(1);
}

fn find_up(name: &str) -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let p = dir.join(name);
        if p.exists() {
            return Some(p);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn load_config() -> Api {
    let mut url = std::env::var("BASEGO_TICKET_API").unwrap_or_default();
    let mut token = std::env::var("BASEGO_TICKET_TOKEN").unwrap_or_default();
    if url.is_empty() || token.is_empty() {
        if let Some(data) = find_up(".ticket.env").and_then(|f| std::fs::read_to_string(f).ok()) {
            for line in data.lines() {
                let Some((k, v)) = line.trim().split_once('=') else { continue };
                let v = v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                if k == "BASEGO_TICKET_API" && url.is_empty() {
                    url = v;
                } else if k == "BASEGO_TICKET_TOKEN" && token.is_empty() {
                    token = v;
                }
            }
        }
    }
    if url.is_empty() || token.is_empty() {
        fail("set BASEGO_TICKET_API and BASEGO_TICKET_TOKEN (env or .ticket.env at the repo root); create a token in admin Dev Tickets → Akses Claude");
    }
    Api { url: url.trim_end_matches('/').to_string(), token }
}

fn number(args: &[String]) -> String {
    let Some(a) = args.first() else { fail("ticket number required") };
    let up = a.to_uppercase();
    let n = up.strip_prefix("T-").unwrap_or(&up);
    n.strip_prefix('#').unwrap_or(n).to_string()
}

fn note_arg(args: &[String], required: bool) -> String {
    let mut note = args.get(1..).unwrap_or(&[]).join(" ");
    if note == "-" {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        note = s;
    }
    if required && note.trim().is_empty() {
        fail("note required (pass text, or - to read stdin)");
    }
    note
}

impl Api {
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> ureq::Response {
        let req = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(60))
            .build()
            .request(method, &format!("{}{}", self.url, path))
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("Content-Type", "application/json");
        let res = match body {
            Some(b) => req.send_string(&b.to_string()),
            None => req.call(),
        };
        match res {
            Ok(r) => r,
            // Non-2xx still carries the JSON error envelope.
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => fail(e.to_string()),
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Envelope {
        let res = self.request(method, path, body);
        let status = res.status();
        let v: Value = match res.into_string().ok().and_then(|s| serde_json::from_str(&s).ok()) {
            Some(v) => v,
            None => fail(format!("{method} {path}: HTTP {status} (bukan JSON)")),
        };
        let env = Envelope {
            success: v["success"].as_bool().unwrap_or(false),
            message: v["message"].as_str().unwrap_or("").to_string(),
            data: v["data"].clone(),
            total: v["meta"]["total"].as_i64(),
        };
        if !env.success {
            fail(format!("{method} {path}: {}", env.message));
        }
        env
    }

    fn download(&self, path: &str, mut dst: PathBuf) -> Result<(), String> {
        let res = self.request("GET", path, None);
        if res.status() != 200 {
            return Err(format!("HTTP {}", res.status()));
        }
        if dst.extension().is_none() {
            let ct = res.content_type().to_string();
            if let Some(ext) = mime_guess::get_mime_extensions_str(&ct).and_then(|e| e.first()) {
                dst.set_extension(ext);
            }
        }
        let mut f = std::fs::File::create(&dst).map_err(|e| e.to_string())?;
        std::io::copy(&mut res.into_reader(), &mut f).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Go `flag`-style parsing: -name value, --name value, -name=value, -all (bool).
fn list(api: &Api, args: &[String]) {
    let mut status = "open,reopen,in_progress".to_string();
    let (mut all, mut platform, mut priority, mut category, mut search, mut limit) = (false, String::new(), String::new(), String::new(), String::new(), 50i64);
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if !a.starts_with('-') || a == "-" {
            break;
        }
        let body = a.trim_start_matches('-');
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        if name == "all" {
            all = inline.map_or(true, |v| v != "false");
            i += 1;
            continue;
        }
        let val = match inline {
            Some(v) => v,
            None => {
                i += 1;
                match args.get(i) {
                    Some(v) => v.clone(),
                    None => {
                        eprintln!("flag needs an argument: -{name}");
                        exit(2);
                    }
                }
            }
        };
        match name {
            "status" => status = val,
            "platform" => platform = val,
            "priority" => priority = val,
            "category" => category = val,
            "search" => search = val,
            "limit" => limit = val.parse().unwrap_or_else(|_| fail(format!("invalid value {val:?} for flag -limit"))),
            _ => {
                eprintln!("flag provided but not defined: -{name}");
                exit(2);
            }
        }
        i += 1;
    }

    let mut q = vec![("limit".to_string(), limit.to_string()), ("sort_by".into(), "priority".into()), ("sort_dir".into(), "desc".into())];
    if !all {
        q.push(("status".into(), status));
    }
    for (k, v) in [("platform", platform), ("priority", priority), ("category", category), ("search", search)] {
        if !v.is_empty() {
            q.push((k.to_string(), v));
        }
    }
    let qs: Vec<String> = q.iter().map(|(k, v)| format!("{k}={}", urlencode(v))).collect();
    let env = api.call("GET", &format!("/dev-api/tickets?{}", qs.join("&")), None);
    let list: Vec<Ticket> = serde_json::from_value(env.data.clone()).unwrap_or_else(|e| fail(format!("decode: {e}")));
    if list.is_empty() {
        println!("Tidak ada tiket.");
        return;
    }
    for t in &list {
        let issue = t.issue.split_whitespace().collect::<Vec<_>>().join(" ");
        let issue = if issue.chars().count() > 110 { format!("{}…", issue.chars().take(110).collect::<String>()) } else { issue };
        println!(
            "#{:<4} {:<8} {:<11} {:<9} {:<12} {} — {}",
            t.number, t.priority, t.category, t.platform, status_label(&t.status), t.module, issue
        );
    }
    if let Some(total) = env.total {
        if total > list.len() as i64 {
            println!("… {} dari {} tiket ditampilkan", list.len(), total);
        }
    }
}

fn show(api: &Api, n: &str) {
    let env = api.call("GET", &format!("/dev-api/tickets/{n}"), None);
    let t: Ticket = serde_json::from_value(env.data["ticket"].clone()).unwrap_or_else(|e| fail(format!("decode: {e}")));
    let comments: Vec<Comment> = serde_json::from_value(env.data["comments"].clone()).unwrap_or_default();
    println!("# Tiket #{} — {} ({})\n", t.number, t.module, t.category);
    let reported: String = t.reported_on.chars().take(16).collect::<String>().replacen('T', " ", 1);
    println!(
        "- Tanggal: {}\n- Platform: {}\n- Role: {}\n- Modul: {}\n- Priority: {}\n- Category: {}\n- Status: {}\n- Pelapor: {}\n",
        reported, t.platform, t.role, t.module, t.priority, t.category, status_label(&t.status), t.reporter
    );
    println!("## Issue\n{}\n", t.issue);
    if !t.steps.is_empty() {
        println!("## Langkah reproduksi\n{}\n", t.steps);
    }
    if !t.expected.is_empty() {
        println!("## Hasil yang diharapkan\n{}\n", t.expected);
    }
    let atts = t.attachments.clone().unwrap_or_default();
    if !atts.is_empty() {
        let dir = std::env::temp_dir().join("basego-tickets").join(t.number.to_string());
        let _ = std::fs::create_dir_all(&dir);
        println!("## Lampiran (sudah diunduh — baca dengan Read tool)");
        for (i, p) in atts.iter().enumerate() {
            let ext = Path::new(p).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            let dst = dir.join(format!("{}{}", i + 1, ext));
            match api.download(&format!("/dev-api/tickets/{}/attachments/{}", t.number, i), dst.clone()) {
                Ok(()) => println!("- {}", dst.display()),
                Err(e) => println!("- gagal mengunduh {p}: {e}"),
            }
        }
        println!();
    }
    if !t.dev_note.is_empty() {
        println!("## Catatan development terakhir ({})\n{}\n", t.dev_by, t.dev_note);
    }
    if !comments.is_empty() {
        println!("## Timeline");
        for c in &comments {
            println!("- {} · {}: {}", c.created_at.format("%d/%m/%Y %H:%M"), c.author, c.body.replace('\n', "\n  "));
        }
    }
}

fn set_status(api: &Api, n: &str, status: &str, note: String) {
    let env = api.call("POST", &format!("/dev-api/tickets/{n}/status"), Some(json!({"status": status, "note": note})));
    let t: Ticket = serde_json::from_value(env.data).unwrap_or_else(|e| fail(format!("decode: {e}")));
    println!("Tiket #{} → {}", t.number, status_label(&t.status));
}

fn main() {
    let api = load_config();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, args)) = argv.split_first() else { usage() };
    match cmd.as_str() {
        "list" | "ls" => list(&api, args),
        "show" | "get" => show(&api, &number(args)),
        "start" => set_status(&api, &number(args), "in_progress", note_arg(args, false)),
        "done" => set_status(&api, &number(args), "done_dev", note_arg(args, true)),
        "ask" | "info" => set_status(&api, &number(args), "need_info", note_arg(args, true)),
        "comment" => {
            let n = number(args);
            api.call("POST", &format!("/dev-api/tickets/{n}/comments"), Some(json!({"body": note_arg(args, true)})));
            println!("Komentar ditambahkan ke tiket #{n}");
        }
        _ => usage(),
    }
}
