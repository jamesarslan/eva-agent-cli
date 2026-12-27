//! `eva` asks the running Eva whether one of her agents started it. The mark in the environment can
//! be taken off, what Eva sees cannot.
#![cfg(any(unix, windows))]

mod common;

use std::path::Path;
use std::process::{Command, Output};





fn eva(home: &Path, marked: bool, line: &[&str]) -> Output {
    let mut eva = Command::new(env!("CARGO_BIN_EXE_eva"));
    eva.args(line)
        .env("HOME", home.join("home"))
        .env("USERPROFILE", home.join("home"))
        .env("EVA_HOME", home.join("eva-home"))
        .env("EVA_NO_FIXED_PATHS", "1")
        .env("NO_COLOR", "1")
        .env_remove("EVA_STARTED_BY_EVA");
    if marked {
        // As in a terminal of the page that a phone opened.
        eva.env("EVA_STARTED_BY_EVA", "page");
    }
    common::run_eva_cmd(&mut eva)
}

fn scratch() -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    for folder in ["home", "eva-home"] {
        std::fs::create_dir_all(scratch.path().join(folder)).unwrap();
    }
    std::fs::write(scratch.path().join("eva-home/eva.toml"), "[server]\nbind = \"127.0.0.1:1\"\n").unwrap();
    scratch
}

const SET: [&str; 4] = ["settings", "set", "local.thinking_level", "low"];

fn settings(home: &Path) -> String {
    String::from_utf8(eva(home, false, &["settings"]).stdout).unwrap()
}

fn is_refused(out: &Output) -> bool {
    let said = String::from_utf8_lossy(&out.stderr);
    !out.status.success() && (said.contains("one of her agents started it") || said.contains("Only a person at this computer can raise it"))
}



#[test]
fn without_a_running_eva_the_mark_decides() {
    let scratch = scratch();
    let home = scratch.path();
    let before = settings(home);
    assert!(is_refused(&eva(home, true, &SET)));
    assert_eq!(settings(home), before);
    assert!(eva(home, false, &SET).status.success());
}


