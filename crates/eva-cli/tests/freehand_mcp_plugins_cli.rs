#![forbid(unsafe_code)]

mod common;

use common::{accept_model_request, run_eva_cmd, wait_child_with_timeout, DEFAULT_ACCEPT_TIMEOUT, DEFAULT_CMD_TIMEOUT};

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "eva-cli-fh-mcp-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(dir.join("home")).expect("create scratch home");
        fs::create_dir_all(dir.join("eva-home")).expect("create scratch eva-home");
        fs::create_dir_all(dir.join("ws")).expect("create scratch workspace");
        fs::create_dir_all(dir.join("empty-bin")).expect("create scratch bin");
        Self { path: dir }
    }

    fn home(&self) -> PathBuf {
        self.path.join("home")
    }

    fn eva_home(&self) -> PathBuf {
        self.path.join("eva-home")
    }

    fn workspace(&self) -> PathBuf {
        self.path.join("ws")
    }

    fn empty_bin(&self) -> PathBuf {
        self.path.join("empty-bin")
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn eva_command(args: &[&str], scratch: &ScratchDir) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eva"));
    cmd.env_remove("EVA_STARTED_BY_EVA").args(args)
        .env("USERPROFILE", scratch.home())
        .env("HOME", scratch.home())
        .env("EVA_HOME", scratch.eva_home())
        .env("EVA_NO_FIXED_PATHS", "1")
        .env("NO_COLOR", "1")
        .env("PATH", scratch.empty_bin())
        .env_remove("EVA_ENDPOINT_KEY")
        .env_remove("EVA_FREEHAND_MODE")
        .env_remove("EVA_WORK_LEVEL")
        .env_remove("FREEHAND_HOME")
        .env_remove("WB_FREEHAND_BIN");
    cmd
}

fn run_eva(args: &[&str], scratch: &ScratchDir) -> Output {
    run_eva_cmd(&mut eva_command(args, scratch))
}





#[test]
fn mcp_web_reader_works_without_search_and_honors_service_settings() {
    let scratch = ScratchDir::new("web-tools");
    let settings = scratch.eva_home().join("settings.toml");
    let run = || {
        let mut child = eva_command(
            &["mcp", "serve", "--read-only", "--plugins", "none"],
            &scratch,
        )
        .current_dir(scratch.workspace())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
        // These requests reach tool validation without making a network request.
        let requests = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"eva_web_search","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eva_web_read","arguments":{"url":"ftp://example.com"}}}"#,
            "\n"
        );
        child
            .stdin
            .take()
            .unwrap()
            .write_all(requests.as_bytes())
            .unwrap();
        let out = wait_child_with_timeout(child, DEFAULT_CMD_TIMEOUT);
        assert!(out.status.success());
        let messages: Vec<_> = std::str::from_utf8(&out.stdout)
            .unwrap()
            .lines()
            .map(|line| {
                let reply: Value = serde_json::from_str(line).unwrap();
                assert_eq!(reply["result"]["isError"], true);
                reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(messages.len(), 2);
        messages
    };
    // Search needs no setup.
    let default = run();
    assert!(default[0].contains("missing or empty 'query'"));
    assert!(default[1].contains("unsupported address scheme"));

    fs::write(&settings, "[web]\nreader_url = \"https://example.com\"\n").unwrap();
    assert_eq!(run(), default);
    fs::write(&settings, "").unwrap();

    // The owner can turn search off. Reading a page still works.
    let set = run_eva(&["settings", "set", "web.search", "off"], &scratch);
    assert!(set.status.success(), "{}", String::from_utf8_lossy(&set.stderr));
    let off = run();
    assert!(off[0].contains("Web search is switched off"), "{}", off[0]);
    assert_eq!(off[1], default[1]);

    // Never switch to a direct page fetch if settings cannot be parsed.
    fs::write(&settings, "[web\n").unwrap();
    assert!(run()
        .iter()
        .all(|message| message.contains("settings.toml")));
}



fn read_http_req(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut expected: Option<usize> = None;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if expected.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head_end = pos + 4;
                        let headers = String::from_utf8_lossy(&buf[..head_end]);
                        let cl = headers
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        expected = Some(head_end + cl);
                    }
                }
                if let Some(total) = expected {
                    if buf.len() >= total {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[test]
fn chat_wires_interactive_question_gate_and_live_todo_events() {
    let scratch = ScratchDir::new("chat-ask-todo");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();

    let responses = vec![
        json!({
            "id": "chatcmpl-1",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_todo",
                        "type": "function",
                        "function": {
                            "name": "update_todo",
                            "arguments": json!({
                                "items": [
                                    {"id": "1", "title": "Confirm target", "status": "in_progress"},
                                    {"id": "2", "title": "Finish report", "status": "pending"}
                                ]
                            }).to_string()
                        }
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        }),
        json!({
            "id": "chatcmpl-2",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_ask",
                        "type": "function",
                        "function": {
                            "name": "ask_user",
                            "arguments": json!({
                                "title": "Quick check",
                                "questions": [{
                                    "id": "mode",
                                    "prompt": "Pick output style",
                                    "options": [
                                        {"id": "short", "label": "Short summary", "recommended": true},
                                        {"id": "full", "label": "Full report"}
                                    ]
                                }]
                            }).to_string()
                        }
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        }),
        json!({
            "id": "chatcmpl-3",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "Using your chosen style: done."
                },
                "finish_reason": "stop"
            }]
        }),
    ];

    let handle = thread::spawn(move || {
        for resp in responses {
            let Some(mut stream) = accept_model_request(&listener, DEFAULT_ACCEPT_TIMEOUT) else {
                break;
            };
            let _ = read_http_req(&mut stream);
            let body = resp.to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(http.as_bytes());
            let _ = stream.flush();
        }
    });

    let ws_str = scratch.workspace().display().to_string();
    let server_url = format!("http://127.0.0.1:{port}");
    let mut child = eva_command(
        &[
            "chat",
            "--workspace",
            &ws_str,
            "--server",
            &server_url,
            "--model",
            "demo-model",
            "--no-web",
            "--no-kits",
        ],
        &scratch,
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("spawn eva chat");

    {
        let mut stdin = child.stdin.take().unwrap();
        // Prompt turn, then pick option 1 for ask_user, then /quit.
        stdin
            .write_all(b"help me plan\n1\n/quit\n")
            .expect("write chat script");
    }

    let out = wait_child_with_timeout(child, DEFAULT_CMD_TIMEOUT);
    handle.join().unwrap();

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "eva chat failed.\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("Tasks (0/2):") && stdout.contains("Confirm target"),
        "expected live todo checklist in stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("Quick check (1 question)") && stdout.contains("Recorded 1 answer."),
        "expected question events in stdout:\n{stdout}"
    );
    assert!(
        stderr.contains("Pick output style") && stderr.contains("Short summary (recommended)"),
        "expected interactive question prompt on stderr:\n{stderr}"
    );
    assert!(
        stdout.contains("Using your chosen style: done."),
        "expected final answer in stdout:\n{stdout}"
    );
}

#[test]
fn mcp_serve_leaves_out_an_app_that_nobody_may_use_yet() {
    use eva_plugins::{MemoryVault, PluginStore};
    use std::collections::{BTreeMap, BTreeSet};

    let scratch = ScratchDir::new("mcp-outside");
    let store = PluginStore::with_default_catalog(scratch.eva_home(), MemoryVault::new()).unwrap();
    let id = store.save_unassigned_account("context7", "Mine", &BTreeMap::new(), &BTreeMap::new()).unwrap().id;
    let ask = || {
        let mut child = eva_command(&["mcp", "serve"], &scratch)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().expect("spawn eva mcp serve");
        let requests = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"cli-test","version":"1.0"}}}"#, "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eva_plugins_list","arguments":{}}}"#, "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"eva_plugin_call","arguments":{"account":"context7","tool":"query-docs"}}}"#, "\n",
        );
        child.stdin.take().unwrap().write_all(requests.as_bytes()).unwrap();
        String::from_utf8(wait_child_with_timeout(child, DEFAULT_CMD_TIMEOUT).stdout).unwrap()
    };
    let closed = ask();
    assert!(!closed.contains(&id), "{closed}");
    assert!(closed.contains("No enabled plugin"), "{closed}");
    store.set_account_engines(&id, true, &BTreeSet::new()).unwrap();
    // With the person's choice the app is listed. The call itself would start its program, so only the list counts.
    let store_says = store.account(&id).unwrap().open_to_programs();
    assert!(store_says);
}
