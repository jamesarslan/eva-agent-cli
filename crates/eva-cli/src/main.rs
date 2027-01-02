//! Unified `eva` command-line interface over `eva-doctor`, `eva-endpoints`,
//! `eva-hardware`, `eva-catalog`, `eva-recommend`, `eva-machines`, and `eva-harness`.
#![forbid(unsafe_code)]

mod asking_off;
mod base;
mod changes;
mod chat;
mod chatgpt_cmd;
mod clipboard;
mod doctor_repair;
mod forget_cmd;
mod front;
mod google_signin;
mod own_programs;
mod full_access;
mod vendor_mcp;
mod harness_cmd;
mod history_cmd;
mod import_cmd;
mod judge_cmd;
mod native_cmd;
mod kits_cmd;
mod lanes_cmd;
mod login;
mod level_cmd;
mod batteries;
mod browser;
mod by_window;
mod mcp_cmd;
mod plugin_bridge;
mod plugins_cmd;
mod program_lookup;
mod sculta_cmd;
mod sessions_cmd;
mod settings_cmd;
mod terminal;
mod trust_cmd;
mod update_cmd;
mod usage_cmd;
mod web_search_cmd;

use std::env;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
#[cfg(test)]
use eva_doctor::check_google_signin;
use eva_doctor::{
    check_google_signin_for, check_lane_key, Counts as DoctorCounts, LaneKeySource, LaneKeySpec,
    Row as DoctorRow, Status as DoctorStatus,
};
use eva_endpoints::{AuthState, DescribedEndpoint, ModelInfo};
use serde::{Deserialize, Serialize};

pub(crate) const ENDPOINT_KEY_ENV: &str = "EVA_ENDPOINT_KEY";

struct HelpCommandEntry {
    name: &'static str,
    summary: &'static str,
}

struct HelpCommandGroup {
    heading: &'static str,
    commands: &'static [HelpCommandEntry],
}

const COMMAND_GROUPS: &[HelpCommandGroup] = &[
    HelpCommandGroup {
        heading: "Chat (start here):",
        commands: &[
            HelpCommandEntry {
                name: "chat",
                summary: "Talk with Eva in this folder. eva alone does the same",
            },
            HelpCommandEntry {
                name: "sessions",
                summary: "List earlier chats, the newest first",
            },
            HelpCommandEntry {
                name: "resume",
                summary: "Go on with an earlier chat",
            },
            HelpCommandEntry {
                name: "stop",
                summary: "End a conversation working in the background",
            },
            HelpCommandEntry {
                name: "doctor",
                summary: "Run health checks on this computer",
            },
            HelpCommandEntry {
                name: "level",
                summary: "Show or change how much Eva may do on this computer without asking",
            },
            HelpCommandEntry {
                name: "native",
                summary: "Save and choose primary and worker models for Eva Native",
            },
            HelpCommandEntry {
                name: "judge",
                summary: "Show or choose the judge, a small second model that looks at commands in Smart",
            },
            HelpCommandEntry {
                name: "trust",
                summary: "Show or say whether you trust a folder, so that the hooks and servers it brings may run by themselves",
            },
        ],
    },
    HelpCommandGroup {
        heading: "More (work and automation):",
        commands: &[
            HelpCommandEntry {
                name: "plugins",
                summary: "List plugin services and manage saved accounts",
            },
            HelpCommandEntry {
                name: "batteries",
                summary: "Show what Eva can use here, and get, try or remove it in one step",
            },
            HelpCommandEntry {
                name: "sculta",
                summary: "Build and check a local 3D model and render a preview",
            },
            HelpCommandEntry {
                name: "mcp",
                summary: "Add tool servers (MCP), or give Eva's tools to another program",
            },
            HelpCommandEntry {
                name: "run",
                summary: "Do one task without a screen",
            },
            HelpCommandEntry {
                name: "kits",
                summary: "List, suggest, inspect, and plan starter kits for a project folder",
            },
            HelpCommandEntry {
                name: "history",
                summary: "Read earlier sessions kept by other agent tools on this computer",
            },
            HelpCommandEntry {
                name: "import",
                summary: "Import earlier conversations from ChatGPT or Claude data exports",
            },
        ],
    },
    HelpCommandGroup {
        heading: "Build (tune and manage):",
        commands: &[
            HelpCommandEntry {
                name: "login",
                summary: "Sign in to a plan or a service, or see what is ready",
            },
            HelpCommandEntry {
                name: "logout",
                summary: "Sign out of a plan or a service",
            },
            HelpCommandEntry {
                name: "chatgpt",
                summary: "Sign in to ChatGPT with Eva's own sign-in, see its models, or sign out",
            },
            HelpCommandEntry {
                name: "usage",
                summary: "Show how much of each plan is left, and tokens and worth by model and account",
            },
            HelpCommandEntry {
                name: "lanes",
                summary: "List, add, enable, disable, reorder, or remove models",
            },
            HelpCommandEntry {
                name: "settings",
                summary: "Show, set, or unset Eva's model and provider settings",
            },
            HelpCommandEntry {
                name: "endpoints",
                summary: "Find running model servers on this computer, or check one address",
            },
            HelpCommandEntry {
                name: "update",
                summary: "Update Eva or show upgrade steps. Use --check to only check",
            },
            HelpCommandEntry {
                name: "forget",
                summary: "Delete all chats, settings and saved keys of Eva on this computer",
            },
            HelpCommandEntry {
                name: "version",
                summary: "Print the version of eva",
            },
            HelpCommandEntry {
                name: "help",
                summary: "Print this message or the help of the given subcommand(s)",
            },
        ],
    },
];


const GROUPED_COMMANDS_HELP: &str = "\
Start:
  eva                Talk with Eva in this folder
  eva \"TASK\"         Send this at once
  eva -c             Go on with the last chat of this folder
  eva -r             Choose an earlier chat
  eva -p \"TASK\"      Do it without a screen
  eva -m MODEL       Use this model
  eva --preset NAME  Use a Native model preset
  eva --no-workers   Work alone
  eva --ask WHEN     Choose when Eva asks (smart, edits, changes, everything)
  eva --yolo         Full access for this start
  eva --add-dir DIR  Open another folder too

Chat (start here):
  chat        Talk with Eva in this folder. eva alone does the same
  sessions    List earlier chats, the newest first
  resume      Go on with an earlier chat
  stop        End a conversation working in the background
  doctor      Run health checks on this computer
  level       Show or change how much Eva may do on this computer without asking
  native      Save and choose primary and worker models for Eva Native
  judge       Show or choose the judge, a small second model for commands in Smart
  trust       Show or say whether you trust a folder and the programs it brings

More (work and automation):
  plugins     List plugin services and manage saved accounts
  batteries   Show what Eva can use here, and get, try or remove it in one step
  sculta      Build and check a local 3D model and render a preview
  mcp         Add tool servers (MCP), or give Eva's tools to another program
  run         Do one task without a screen
  kits        List, suggest, inspect, and plan starter kits for a project folder
  history     Read earlier sessions kept by other agent tools on this computer
  import      Import earlier conversations from ChatGPT or Claude data exports

Build (tune and manage):
  login       Sign in to a plan or a service, or see what is ready
  logout      Sign out of a plan or a service
  chatgpt     Sign in to ChatGPT with Eva's own sign-in, see its models, or sign out
  usage       Show how much of each plan is left, and tokens and worth by model and account
  lanes       List, add, enable, disable, reorder, or remove models
  settings    Show, set, or unset Eva's model and provider settings
  endpoints   Find running model servers on this computer, or check one address
  update      Update Eva or show upgrade steps. Use --check to only check
  forget      Delete all chats, settings and saved keys of Eva on this computer
  version     Print the version of eva
  help        Print this message or the help of the given subcommand(s)

Run 'eva help all' for the complete command reference.";

const ABOUT: &str = "Eva is a coding agent for your terminal. Type eva in a folder to start.";

#[derive(Parser)]
#[command(
    name = "eva",
    about = ABOUT,
    version,
    override_usage = "eva [OPTIONS] [COMMAND | TASK]",
    help_template = "{before-help}{about-with-newline}\n{usage-heading} {usage}{after-help}\n\nOptions:\n{options}",
    after_help = GROUPED_COMMANDS_HELP
)]
pub(crate) struct Cli {
    /// Print one JSON document and nothing else.
    #[arg(long, global = true)]
    json: bool,

    /// Disable fixed-place external program lookups (used by tests).
    #[arg(long, global = true, hide = true)]
    no_fixed_program_paths: bool,

    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {









    /// Show or change how much Eva may do on this computer without asking (safe, balanced, turbo).
    Level(level_cmd::LevelArgs),

    /// Choose main and worker models for Eva Native on this computer.
    Native {
        #[command(subcommand)]
        action: Option<native_cmd::Action>,
    },

    /// Show or choose the judge, a small second model that looks at commands in Smart.
    Judge(judge_cmd::JudgeArgs),

    /// Show or say whether you trust a folder, so that the hooks and servers it brings may run.
    Trust(trust_cmd::TrustArgs),

    /// Run health checks on this machine.
    Doctor {
        /// Check groups to run; all of them when omitted.
        ids: Vec<String>,

        /// Also run active checks that may prompt for permission.
        #[arg(long)]
        active: bool,

        /// Repair what Eva can repair safely, keep a copy of every file it replaces, and check again.
        #[arg(long)]
        fix: bool,

        /// Show what --fix would do without changing anything.
        #[arg(long)]
        dry_run: bool,
    },



    /// Import earlier conversations from ChatGPT or Claude data exports.
    Import {
        #[command(subcommand)]
        action: import_cmd::ImportAction,
    },



    /// Sign in to a plan or a service, and choose a model of it.
    Login(login::shell::LoginArgs),

    /// Sign out of a plan or a service.
    Logout(login::shell::LogoutArgs),

    /// Sign in to ChatGPT with Eva's own sign-in, see its models, or sign out.
    Chatgpt {
        #[command(subcommand)]
        action: Option<chatgpt_cmd::Action>,
    },

    /// List, add, enable, disable, reorder, or remove models; change the order Eva uses now.
    Lanes {
        #[command(subcommand)]
        action: Option<lanes_cmd::LanesAction>,
    },

    /// List, suggest, inspect, and plan starter kits for a project folder.
    Kits {
        #[command(subcommand)]
        action: Option<kits_cmd::KitsAction>,
    },

    /// List plugin services and manage saved accounts.
    Plugins {
        #[command(subcommand)]
        action: Option<plugins_cmd::PluginsAction>,
    },

    /// Show what Eva can use here, and get, try or remove it in one step.
    Batteries {
        #[command(subcommand)]
        action: Option<batteries::BatteriesAction>,
    },
    /// Build, render, and verify one `.sculta` 3D scene in this folder.
    Sculta {
        #[command(subcommand)]
        action: sculta_cmd::ScultaAction,
    },

    /// Add tool servers (MCP), or give Eva's tools to another program.
    Mcp {
        #[command(subcommand)]
        action: mcp_cmd::McpAction,
    },


    /// Read earlier sessions kept by other agent tools on this computer.
    History(history_cmd::HistoryArgs),


    /// Find running model servers on this machine, or check one address.
    #[command(
        after_help = "Environment:\n  EVA_ENDPOINT_KEY  API key sent when checking an address that requires one."
    )]
    Endpoints {
        /// Server address to check instead of scanning loopback ports.
        address: Option<String>,

        /// Loopback port to skip during the local scan.
        #[arg(long)]
        skip_port: Option<u16>,
    },


    /// Do one task without a screen.
    #[command(after_help = harness_cmd::told::short(), after_long_help = harness_cmd::told::long())]
    Run(harness_cmd::run::RunArgs),


    /// Talk with Eva in this folder, the same as eva alone.
    #[command(
        after_help = "Environment:\n  EVA_ENDPOINT_KEY  API key sent when contacting a model server that requires one."
    )]
    Chat {
        #[command(flatten)]
        args: chat::ChatArgs,
    },











    /// List your sessions, the newest first.
    Sessions {
        #[command(subcommand)]
        action: Option<sessions_cmd::SessionsAction>,
        /// Delete old saved conversations after asking once.
        #[arg(long)]
        clean: bool,
        /// Only conversations unused for at least this long (for example 30d, 14d, 12h). Defaults to 30d with --clean.
        #[arg(long, value_name = "AGE")]
        older_than: Option<String>,
        /// Include runs and put-away conversations in the printed list.
        #[arg(long)]
        all: bool,
    },

    /// Go on with an earlier session.
    Resume {
        /// Its ID, short ID, or words of its name. Without one you choose from a list.
        words: Vec<String>,
    },

    /// Stop a conversation that is working in the background.
    Stop {
        /// Its ID or short ID. Optional when only one works on.
        id: Option<String>,
    },

    /// Show, set, or unset Eva's model and provider settings.
    Settings {
        #[command(subcommand)]
        action: Option<settings_cmd::SettingsAction>,
    },



    /// Update Eva or show upgrade steps. Use --check to only check.
    Update(update_cmd::UpdateArgs),
    /// Delete all chats, settings and saved keys of Eva on this computer.
    Forget(forget_cmd::ForgetArgs),


    /// Show how much of each plan is left, and tokens and worth by model and account.
    Usage(usage_cmd::UsageArgs),

    /// Print the version of eva.
    Version,
}




#[derive(Serialize)]
struct DoctorOutput {
    checks: Vec<DoctorRow>,
    counts: DoctorCounts,
    ok: bool,
    /// Only with `--fix` or `--dry-run`.
    #[serde(skip_serializing_if = "Option::is_none")]
    repairs: Option<Vec<eva_doctor::Repair>>,
}

/// `eva doctor --fix`, or `--dry-run` to only show what it would do.
#[derive(Clone, Copy)]
struct DoctorRepair {
    dry_run: bool,
}










#[derive(Serialize)]
struct VersionOutput<'a> {
    name: &'a str,
    version: &'a str,
    home: String,
    daemon_running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    daemon_version: Option<String>,
}

#[derive(Serialize)]
struct ErrorOutput<'a> {
    error: &'a str,
}


#[derive(Clone, Copy)]
pub(crate) struct Style {
    color: bool,
}

impl Style {
    fn detect(json: bool) -> Self {
        Self { color: !json && eva_tui::colour_on(io::stdout().is_terminal()) }
    }

    #[allow(dead_code)]
    pub(crate) fn detect_term() -> Self {
        Self { color: eva_tui::colour_on(io::stdout().is_terminal()) }
    }

    pub(crate) fn for_stderr() -> Self {
        Self { color: eva_tui::colour_on(io::stderr().is_terminal()) }
    }

    #[cfg(test)]
    pub(crate) fn plain() -> Self {
        Self { color: false }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub(crate) fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub(crate) fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    pub(crate) fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }

    pub(crate) fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub(crate) fn accent(&self, text: &str) -> String {
        self.paint("36", text)
    }
}

fn main() -> ExitCode {
    match run_main() {
        Ok(code) => code,
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io::stderr(), "Output error: {err}");
            ExitCode::from(1)
        }
    }
}
fn is_help_all_invocation(args: &[String]) -> bool {
    let filtered: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--no-fixed-program-paths")
        .collect();
    filtered.as_slice() == ["help", "all"]
}

fn render_subcommands(out: &mut String, cmd: &clap::Command, indent: usize) {
    let pad = " ".repeat(indent);
    for sub in cmd.get_subcommands() {
        if sub.is_hide_set() || sub.get_name() == "help" {
            continue;
        }
        let aliases: Vec<&str> = sub.get_all_aliases().collect();
        let alias_suffix = if aliases.is_empty() {
            String::new()
        } else {
            format!(" [aliases: {}]", aliases.join(", "))
        };
        let summary = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
        let first_line = summary.lines().next().unwrap_or("").trim_end_matches('.');
        out.push_str(&format!("{pad}{:<15} {first_line}{alias_suffix}\n", sub.get_name()));
        render_subcommands(out, sub, indent + 2);
    }
}

fn render_help_all() -> String {
    let cmd = Cli::command();
    let mut out = String::new();
    out.push_str("Eva command reference\n\nUsage: eva [OPTIONS] [COMMAND | TASK]\n");
    out.push_str("\nStart (options of eva alone):\n");
    for (flag, summary) in front::HELP_OPTIONS {
        out.push_str(&format!("  {flag:<30} {summary}\n"));
    }
    for group in COMMAND_GROUPS {
        out.push('\n');
        out.push_str(group.heading);
        out.push('\n');
        for entry in group.commands {
            let sub = cmd.find_subcommand(entry.name);
            let alias_suffix = sub
                .map(|s| s.get_all_aliases().collect::<Vec<_>>())
                .filter(|list| !list.is_empty())
                .map(|list| format!(" [aliases: {}]", list.join(", ")))
                .unwrap_or_default();
            out.push_str(&format!(
                "  {:<11} {}{}\n",
                entry.name, entry.summary, alias_suffix
            ));
            if let Some(sub) = sub {
                render_subcommands(&mut out, sub, 4);
            }
        }
    }
    out.push_str("\nOptions:\n");
    out.push_str("  --json         Print one JSON document and nothing else\n");
    out.push_str("  -h, --help     Print help\n");
    out.push_str("  -V, --version  Print version\n");
    out
}

fn run_help_all() -> io::Result<ExitCode> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(render_help_all().as_bytes())?;
    Ok(ExitCode::SUCCESS)
}


/// Read a command. When it was refused because of words that belong to no command, the way to say
/// them to Eva comes with the error.
fn parse(args: &[String]) -> Cli {
    use clap::error::ErrorKind::{InvalidSubcommand, UnknownArgument};
    Cli::try_parse().unwrap_or_else(|error| {
        let words = args.len() > 1 && !args.iter().any(|arg| arg.starts_with('-'));
        if words && matches!(error.kind(), UnknownArgument | InvalidSubcommand) && chat::at_terminal() {
            let _ = error.print();
            eprintln!("\nTo say this to Eva, put it in quotes: eva \"{}\"", args.join(" "));
            std::process::exit(error.exit_code());
        }
        error.exit()
    })
}

/// Make the folder of a settings file. When that is the first thing in a new data folder, Eva starts
/// there like every new install.
pub(crate) fn make_folder_of_settings(folder: &Path) -> io::Result<()> {
    if folder == eva_data_dir() { eva_worklevel::begin(folder) } else { eva_worklevel::make_data_folder(folder) }
}

fn run_main() -> io::Result<ExitCode> {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if is_help_all_invocation(&raw_args) {
        return run_help_all();
    }
    // Before anything is started: no agent, command, editor or Git filter inherits them.
    eva_router::take_own_keys(google_key_variables(&base::resolve_eva_home()));
    eva_router::take_own_keys(eva_webtools::KITESURF_KEYS);
    let cli = match front::door(&raw_args, || front::known(&Cli::command())) {
        front::Door::Command => parse(&raw_args),
        front::Door::No(why) => return emit_error(&why, false, 2),
        front::Door::Front(asked) if chat::at_terminal() && !asked.print => {
            // Whether Eva is behind this is found out beside the start, see `person::begin`.
            asking_off::mark_for_children();
            let args = match chat::ChatArgs::typed(&asked.options) {
                Ok(args) => args.common,
                Err(why) => why.exit(),
            };
            let ask = front::Ask { args, which: asked.which, first: asked.first, model: asked.model };
            return front::run(ask, &Style::detect(false));
        }
        front::Door::Front(mut asked) => {
            let wanted = asked.model.take();
            match front::to_run(&asked) {
                Some(args) => {
                    let mut cli = Cli::parse_from(args);
                    if let (Some(wanted), Command::Run(run_args)) = (wanted, &mut cli.command) {
                        match front::models::find(&eva_data_dir(), &wanted) {
                            Ok(chosen) => chosen.apply_to(&mut run_args.common),
                            Err(why) => return emit_error(&why, cli.json, 2),
                        }
                    }
                    cli
                }
                None if raw_args.is_empty() => Cli::parse(),
                None => return emit_error("A conversation needs a terminal. For a script there is eva run.", false, 2),
            }
        }
    };
    if cli.no_fixed_program_paths {
        program_lookup::disable_fixed_paths();
    }
    let style = Style::detect(cli.json);
    // Everything except the two commands that may raise the safety level marks itself, so whatever
    // it starts (chat commands, workers, checks) cannot raise the level through `eva level`.
    // Phone, messaging and browser pairing check the caller mark before continuing because
    // handing a phone or a browser the sign-in token needs a person at the computer. They start
    // nothing. `eva setup --server` checks the mark for the same reason.
    // `eva route` does not mark itself either: it checks the mark, because changing who does the
    // work (for instance away from Antigravity only) needs a person at the computer.
    let keeps_caller_mark = matches!(cli.command, Command::Level(_));
    if !keeps_caller_mark {
        asking_off::mark_for_children();
    }
    // This one is asked by another Eva, who reads its own refusal.
    let says_no_itself = false;
    let update_report = cli.json && matches!(cli.command, Command::Update(_));
    if !says_no_itself && !update_report && changes::changes_eva(&cli.command, false) && asking_off::an_agent_asks() {
        // Asked last, because it reads the data folder.
        let new_here = false;
        if changes::changes_eva(&cli.command, new_here) {
            return emit_error(changes::REFUSED, cli.json, 2);
        }
    }
    // These write into the data folder through another crate, which knows no levels.
    let keeps_an_app = matches!(cli.command, Command::Mcp { .. } | Command::Plugins { .. } | Command::Batteries { .. });
    if keeps_an_app && changes::changes_eva(&cli.command, false) {
        // When the folder cannot be made, the command itself says so.
        let _ = eva_worklevel::begin(&eva_data_dir());
    }
    match cli.command {
        Command::Doctor { ids, active, fix, dry_run } => {
            let repair = (fix || dry_run).then_some(DoctorRepair { dry_run });
            run_doctor(&ids, active, repair, cli.json, &style)
        }
        Command::Trust(args) => trust_cmd::run_trust(args, cli.json),
        Command::Native { action } => native_cmd::run(action, cli.json),
        Command::Judge(args) => judge_cmd::run_judge(args, cli.json),
        Command::Level(args) => level_cmd::run_level(args, cli.json, &style),
        Command::Import { action } => import_cmd::run_import(action, cli.json, &style),
        Command::Kits { action } => kits_cmd::run_kits(action, cli.json, &style),
        Command::Plugins { action } => plugins_cmd::run_plugins(action, cli.json, &style),
        Command::Batteries { action } => batteries::run(action, cli.json, &style),
        Command::Sculta { action } => sculta_cmd::run(action, cli.json),
        Command::Mcp { action } => mcp_cmd::run_mcp(action, cli.json),
        Command::History(args) => history_cmd::run_history(args, cli.json, &style),
        Command::Endpoints { address, skip_port } => {
            run_endpoints(address.as_deref(), skip_port, cli.json, &style)
        }
        Command::Run(args) => {
            // It keeps a chat there. When the folder cannot be made, keeping the chat says so.
            let _ = eva_worklevel::begin(&eva_data_dir());
            harness_cmd::run::run(&args, cli.json)
        }
        Command::Chat { args } => chat::run(&args, cli.json, &style),
        Command::Sessions { action: None | Some(sessions_cmd::SessionsAction::List), clean, older_than, all } => {
            sessions_cmd::run_sessions(clean, older_than.as_deref(), all, cli.json, &style)
        }
        Command::Resume { words } => {
            let query = words.join(" ");
            let query = (!query.trim().is_empty()).then_some(query.as_str());
            sessions_cmd::run_resume(query, cli.json, &style)
        }
        Command::Stop { id } => front::going_on::run_stop(id.as_deref(), cli.json, &style),
        Command::Settings { action } => settings_cmd::run_settings(action.unwrap_or(settings_cmd::SettingsAction::Show), cli.json, &style),
        Command::Login(args) => login::shell::login(&args, cli.json, &style),
        Command::Logout(args) => login::shell::logout(&args, cli.json),
        Command::Chatgpt { action } => chatgpt_cmd::run(action, cli.json),
        Command::Lanes { action } => lanes_cmd::run_lanes(action, cli.json, &style),
        Command::Update(args) => update_cmd::run_update(&args, cli.json, &style),
        Command::Forget(args) => forget_cmd::run(&args, cli.json, asking_off::started_by_eva()),
        Command::Usage(args) => usage_cmd::run_usage(&args, cli.json, &style),
        Command::Version => run_version(cli.json),
    }
}


pub(crate) fn out_line(line: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(line.as_bytes())?;
    out.write_all(b"\n")?;
    out.flush()
}

pub(crate) fn print_json<T: Serialize>(value: &T) -> io::Result<ExitCode> {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            out_line(&text)?;
            Ok(ExitCode::SUCCESS)
        }
        Err(err) => {
            let _ = writeln!(io::stderr(), "Failed to format JSON output: {err}");
            Ok(ExitCode::from(1))
        }
    }
}

pub(crate) fn emit_error(message: &str, json: bool, code: u8) -> io::Result<ExitCode> {
    if json {
        let _ = print_json(&ErrorOutput { error: message })?;
    } else {
        let _ = writeln!(io::stderr(), "{}", eva_tui::clean(message));
    }
    Ok(ExitCode::from(code))
}


fn run_version(json: bool) -> io::Result<ExitCode> {
    let version = env!("CARGO_PKG_VERSION");
    let data_dir = base::resolve_eva_home();
    if json {
        return print_json(&VersionOutput {
            name: "eva",
            version,
            home: data_dir.display().to_string(),
            daemon_running: false,
            daemon_version: None,
        });
    }
    out_line(&format!("eva {version}"))?;
    Ok(ExitCode::SUCCESS)
}


const GOOGLE_SIGNIN_CHECK_ID: &str = "google-signin";
const PAGE_READING_CHECK_ID: &str = "page-reading";
const WORK_LEVEL_CHECK_ID: &str = "work-level";

/// The safety level row: ok at Safe and Balanced, a plain warning at Turbo or when the file is broken.
fn check_work_level(data_dir: &Path) -> DoctorRow {
    let title = "Safety level";
    match eva_worklevel::read(data_dir) {
        Err(msg) => DoctorRow::new(
            WORK_LEVEL_CHECK_ID,
            title,
            DoctorStatus::Warn,
            msg,
            "eva level safe",
        ),
        Ok(c) if c.level == eva_worklevel::WorkLevel::Turbo => DoctorRow::new(
            WORK_LEVEL_CHECK_ID,
            title,
            DoctorStatus::Warn,
            format!("Turbo: {}", level_cmd::tagline(c.level)),
            "Use Turbo only on a spare machine or a container. To lower it, run eva level balanced.",
        ),
        Ok(c) if c.set_at.is_none() && eva_worklevel::usual(data_dir) != c.level => {
            let level = eva_worklevel::usual(data_dir);
            DoctorRow::ok(WORK_LEVEL_CHECK_ID, title, format!("A new Eva starts at {}: {}", level.title(), level_cmd::tagline(level)))
        }
        Ok(c) => DoctorRow::ok(
            WORK_LEVEL_CHECK_ID,
            title,
            format!("{}: {}", c.level.title(), level_cmd::tagline(c.level)),
        ),
    }
}
const AGENT_DOCTOR_CHECKS: &[&str] = &["data-dir", "settings-file", "clis", "local-model"];

const LOCAL_PAGE_READER_URL: &str = "http://127.0.0.1:3002";

fn detected_local_page_reader(rows: &[DoctorRow]) -> Option<&'static str> {
    rows.iter().find_map(|row| {
        if row.id == "port-firecrawl"
            && row.status == DoctorStatus::Ok
            && row.detail.contains("running on port 3002")
        {
            Some(LOCAL_PAGE_READER_URL)
        } else {
            None
        }
    })
}

/// The page-reading service answering at [`LOCAL_PAGE_READER_URL`] on this computer, from the
/// doctor's port rows when they were checked, otherwise from a fresh port check.
fn local_page_reader_on_this_computer(rows: &[DoctorRow]) -> Option<&'static str> {
    detected_local_page_reader(rows).or_else(|| {
        if rows.iter().any(|r| r.id == "port-firecrawl") {
            None
        } else {
            eva_doctor::run_local(Some(&["ports"]), false)
                .ok()
                .and_then(|port_rows| detected_local_page_reader(&port_rows))
        }
    })
}

/// How a page-reading service answered the doctor's one request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReaderProbe {
    Answering,
    Rejected(u16),
    BadStatus(u16),
    NoAnswer(String),
}

impl ReaderProbe {
    fn is_answering(&self) -> bool {
        matches!(self, ReaderProbe::Answering)
    }

    /// The end of a sentence about the service, such as "is answering".
    fn says(&self) -> String {
        match self {
            ReaderProbe::Answering => "is answering".to_string(),
            ReaderProbe::Rejected(status) => format!("rejected the request (HTTP {status})"),
            ReaderProbe::BadStatus(status) => format!("returned HTTP {status}"),
            ReaderProbe::NoAnswer(err) => format!("did not answer ({err})"),
        }
    }
}

/// Send one GET to a page-reading service, with the key from `key_env` when that variable is set.
fn probe_page_reader(url: &str, key_env: Option<&str>) -> ReaderProbe {
    let mut headers = Vec::new();
    if let Some(env_name) = key_env {
        if let Some(key) = eva_router::own_key(env_name) {
            if !key.trim().is_empty() {
                headers.push(("Authorization".to_string(), format!("Bearer {}", key.trim())));
            }
        }
    }

    let transport = eva_webtools::UreqTransport;
    let req = eva_webtools::HttpRequest {
        method: eva_webtools::HttpMethod::Get,
        url: url.to_string(),
        headers,
        body: None,
        timeout: std::time::Duration::from_secs(3),
        max_response_bytes: 16 * 1024,
        resolved_addrs: None,
    };

    match eva_webtools::HttpTransport::send(&transport, req) {
        Ok(resp) if resp.status == 401 || resp.status == 403 => ReaderProbe::Rejected(resp.status),
        Ok(resp) if matches!(resp.status, 200..=405) => ReaderProbe::Answering,
        Ok(resp) => ReaderProbe::BadStatus(resp.status),
        Err(err) => ReaderProbe::NoAnswer(err.to_string()),
    }
}



/// The "Page reading" row for `eva chat` and `eva run`.
fn check_page_reading_agent(
    settings: Option<&settings_cmd::EffectiveSettings>,
    local_reader_url: Option<&str>,
) -> DoctorRow {
    let cli_url = settings.and_then(|s| s.web_reader_url.value.as_deref());
    let cli_key_env = settings.and_then(|s| s.web_reader_key_env.value.as_deref());
    let settings_file = settings
        .map(|s| s.settings_path.display().to_string())
        .unwrap_or_else(|| settings_cmd::SETTINGS_FILE_NAME.to_string());

    if let Some(url) = cli_url {
        let probe = probe_page_reader(url, cli_key_env);
        let detail = format!(
            "`eva chat` and `eva run` use the page-reading service at {url} ({settings_file}); it {}.",
            probe.says()
        );
        if probe.is_answering() {
            return DoctorRow::ok(PAGE_READING_CHECK_ID, "Page reading", detail);
        }
        let fix = match probe {
            ReaderProbe::Rejected(_) => {
                "Check the API key environment variable configured in web.reader_key_env."
            }
            _ => "Start the page-reading service or run `eva settings unset web.reader_url` to use the built-in reader.",
        };
        return DoctorRow::new(
            PAGE_READING_CHECK_ID,
            "Page reading",
            DoctorStatus::Warn,
            detail,
            fix,
        );
    }

    if let Some(detected) = local_reader_url {
        return DoctorRow::ok(
            PAGE_READING_CHECK_ID,
            "Page reading",
            format!(
                "A page-reading service is answering on this computer at {detected}, but `eva chat`/`eva run` is not set to use it (pages are read with the built-in page reader). To use it: eva settings set web.reader_url {detected}"
            ),
        );
    }
    DoctorRow::ok(
        PAGE_READING_CHECK_ID,
        "Page reading",
        "Using the built-in page reader: no page-reading service is set. To set one for `eva chat` and `eva run`: eva settings set web.reader_url <url>.",
    )
}


pub(crate) struct CliDoctorEnv {
    inner: eva_doctor::RealEnv,
    data_dir: Option<PathBuf>,
}

impl CliDoctorEnv {
    pub(crate) fn with_data_dir(data_dir: PathBuf) -> Self {
        Self {
            inner: eva_doctor::RealEnv::new(),
            data_dir: Some(data_dir),
        }
    }
}

impl eva_doctor::HostEnv for CliDoctorEnv {
    fn os(&self) -> eva_doctor::Os {
        self.inner.os()
    }

    fn arch(&self) -> &str {
        self.inner.arch()
    }

    fn run(&self, argv: &[&str], timeout: std::time::Duration) -> (Option<i32>, String) {
        self.inner.run(argv, timeout)
    }

    fn run_discard_stdout(
        &self,
        argv: &[&str],
        timeout: std::time::Duration,
    ) -> eva_doctor::CommandOutcome {
        self.inner.run_discard_stdout(argv, timeout)
    }

    fn which(&self, name: &str) -> Option<String> {
        program_lookup::find_program(name).map(|p| p.to_string_lossy().into_owned())
    }

    fn read_file(&self, path: &Path) -> Option<String> {
        self.inner.read_file(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn listening(&self, port: u16) -> bool {
        self.inner.listening(port)
    }

    fn local_text(&self, port: u16, path: &str) -> String {
        self.inner.local_text(port, path)
    }

    fn env_var(&self, name: &str) -> Option<String> {
        self.inner.env_var(name).or_else(|| eva_router::own_key(name))
    }

    fn home_dir(&self) -> Option<PathBuf> {
        self.inner.home_dir()
    }

    fn data_dir(&self) -> PathBuf {
        self.data_dir
            .clone()
            .unwrap_or_else(|| self.inner.data_dir())
    }

    fn ensure_writable(&self, dir: &Path) -> bool {
        self.inner.ensure_writable(dir)
    }

    fn is_kept_out(&self, dir: &Path) -> bool {
        self.inner.is_kept_out(dir)
    }

    fn dir_mode(&self, dir: &Path) -> Option<u32> {
        self.inner.dir_mode(dir)
    }

    fn file_mode(&self, path: &Path) -> Option<u32> {
        self.inner.file_mode(path)
    }

    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        self.inner.free_bytes(dir)
    }

    fn folder_total(&self, dir: &Path) -> eva_doctor::FolderTotal {
        self.inner.folder_total(dir)
    }

    fn probe_vault(&self) -> eva_doctor::VaultInfo {
        self.inner.probe_vault()
    }

    fn vault_has_secret(&self, key: &str) -> Option<bool> {
        use eva_plugins::Vault;
        base::CliVault::open(&self.data_dir())
            .has(eva_plugins::VAULT_SERVICE, key)
            .ok()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ConfiguredLane {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) kind: String,
    pub(crate) key_spec: Option<LaneKeySpec>,
    pub(crate) reach: LaneReach,
}

/// Where a configured lane answers. Empty fields are not set.
#[derive(Clone, Default)]
pub(crate) struct LaneReach {
    /// Restrictions from the original [[lanes]] entry, if any.
    pub(crate) policy: Option<lanes_cmd::LanePolicy>,
    /// An older daemon endpoint can be named in the terminal, never tried by default.
    pub(crate) legacy_local: bool,
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) project_id: String,
    pub(crate) location: String,
    pub(crate) thinking_level: String,
    /// A key written into eva.toml itself.
    pub(crate) inline_key: String,
    /// The program of a lane that uses the ChatGPT sign-in.
    pub(crate) bin: String,
    /// User-configured silence timeout override in seconds (`None` uses the default).
    pub(crate) timeout_secs: Option<u64>,
}

impl std::fmt::Debug for LaneReach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaneReach")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Default, Deserialize)]
struct DaemonLanesFile {
    #[serde(default)]
    lanes: Vec<lanes_cmd::RawLaneEntry>,
    #[serde(default)]
    models: Option<DaemonModelsSection>,
}

#[derive(Debug, Default, Deserialize)]
struct DaemonModelsSection {
    #[serde(default)]
    tier1_vertex_adc: Option<DaemonLegacyVertex>,
    // Unknown or malformed old endpoints must not break other configured lanes.
    tier2_windows_gpu: Option<toml::Value>,
    tier4_fedora_local: Option<toml::Value>,
}

#[derive(Debug, Deserialize)]
struct DaemonLegacyVertex {
    #[serde(default = "default_true_bool")]
    enabled: bool,
    #[serde(default)]
    label: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct MinimalSettingsFile {
    #[serde(default)]
    model: MinimalModelSection,
}

#[derive(Debug, Default, Deserialize)]
struct MinimalModelSection {
    #[serde(default)]
    provider: Option<String>,
}

fn is_loopback_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(&trimmed);
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port
            .split(']')
            .next()
            .map(|h| h.trim_start_matches('['))
            .unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

fn lane_key_spec_for(entry: &lanes_cmd::RawLaneEntry, id: &str, label: &str) -> Option<LaneKeySpec> {
    let source = entry.key_source(!is_loopback_url(&entry.base_url))?;
    Some(LaneKeySpec { lane_id: id.to_string(), label: label.to_string(), source })
}

/// A key written into eva.toml itself, not a pointer to one.
fn inline_key(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with("env:") || raw.starts_with("vault:") {
        String::new()
    } else {
        raw.to_string()
    }
}

/// Whether a configured lane signs in with a Vertex API key (not a service account file or bare ADC).
pub(crate) fn lane_uses_api_key(lane: &ConfiguredLane) -> bool {
    lane.kind == "vertex" && lane.key_spec.is_some() && lane_credentials_file(lane).is_none()
}

/// The service account JSON file path of a configured Vertex lane, if any.
pub(crate) fn lane_credentials_file(lane: &ConfiguredLane) -> Option<&str> {
    if lane.kind != "vertex" {
        return None;
    }
    match lane.key_spec.as_ref().map(|s| &s.source) {
        Some(LaneKeySource::CredentialsFile(path)) => Some(path.as_str()),
        _ => None,
    }
}

/// Put lasting Google lanes (API key or service account file) ahead of bare Google sign-in lanes,
/// leaving non-Vertex lanes at their exact positions.
pub(crate) fn prefer_lasting_configured_google_lanes(lanes: &mut [ConfiguredLane]) {
    let mut write = 0;
    for read in 0..lanes.len() {
        if lanes[read].kind != "vertex" || lanes[read].key_spec.is_none() {
            continue;
        }
        while write < read && lanes[write].kind != "vertex" {
            write += 1;
        }
        let mut dst = read;
        for prev in (write..read).rev() {
            if lanes[prev].kind == "vertex" {
                lanes.swap(prev, dst);
                dst = prev;
            }
        }
        write += 1;
    }
}

/// Register all configured key/service-account file paths (including disabled lanes,
/// `GOOGLE_APPLICATION_CREDENTIALS`, and `CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE`) with
/// `eva-approvals` so commands and tools that read or change them ask.
pub(crate) fn protect_google_secret_files(data_dir: &Path) {
    let home = base::home_dir();
    let protect = |raw: &str| {
        eva_approvals::protect_secret_file(&eva_router::expand_user_path(raw, Some(&home)));
    };
    let text = fs::read_to_string(data_dir.join(base::CONFIG_FILE_NAME)).unwrap_or_default();
    for lane in &toml::from_str::<DaemonLanesFile>(&text).unwrap_or_default().lanes {
        protect(&lane.api_key_file);
        protect(&lane.credentials_file);
    }
    for var in ["GOOGLE_APPLICATION_CREDENTIALS", eva_router::GCLOUD_CREDENTIAL_OVERRIDE_ENV] {
        if let Ok(raw) = env::var(var) {
            protect(&raw);
        }
    }
}

/// The variables that hold a key for Google, of every lane of the file, also of one that is
/// switched off. A file that cannot be read has none: the command itself says what is wrong.
fn google_key_variables(data_dir: &Path) -> Vec<String> {
    let text = fs::read_to_string(data_dir.join(base::CONFIG_FILE_NAME)).unwrap_or_default();
    let file = toml::from_str::<DaemonLanesFile>(&text).unwrap_or_default();
    let google = file.lanes.iter().filter(|lane| lane.kind.trim().eq_ignore_ascii_case("vertex"));
    google
        .filter_map(|lane| match lane_key_spec_for(lane, "", "")?.source {
            LaneKeySource::EnvVar(name) => Some(name),
            _ => None,
        })
        .collect()
}

/// Look up a key variable in the environment, then in `<data_dir>/secrets.env`.
pub(crate) fn env_or_secret(data_dir: &Path, name: &str) -> Option<String> {
    if let Some(value) = eva_router::own_key(name) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    secret_from_file(&data_dir.join("secrets.env"), name)
}

fn secret_from_file(path: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            if key.trim() == name {
                let clean = value.trim().trim_matches('"').trim_matches('\'').trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

pub(crate) fn try_load_configured_lanes(
    data_dir: &Path,
    settings_vertex: bool,
) -> Result<Vec<ConfiguredLane>, String> {
    read_configured_lanes(data_dir, settings_vertex, false)
}

/// Include explicit terminal choices without changing service or doctor discovery.
fn terminal_lanes(data_dir: &Path) -> Result<Vec<ConfiguredLane>, String> {
    read_configured_lanes(data_dir, false, true)
}

fn read_configured_lanes(
    data_dir: &Path,
    settings_vertex: bool,
    terminal: bool,
) -> Result<Vec<ConfiguredLane>, String> {
    let mut lanes = Vec::new();
    let config_path = data_dir.join(base::CONFIG_FILE_NAME);
    if config_path.is_file() {
        let raw = fs::read_to_string(&config_path)
            .map_err(|e| format!("Could not read config file '{}': {e}", config_path.display()))?;
        let parsed = toml::from_str::<DaemonLanesFile>(&raw)
            .map_err(|e| settings_cmd::format_toml_parse_error(&config_path, &raw, &e))?;
        if !parsed.lanes.is_empty() {
                for (idx, entry) in parsed.lanes.iter().enumerate() {
                    if !entry.enabled {
                        continue;
                    }
                    let kind = entry.kind.trim().to_ascii_lowercase();
                    if kind.is_empty() {
                        continue;
                    }
                    let id = if entry.id.trim().is_empty() {
                        format!("lane-{}", idx + 1)
                    } else {
                        entry.id.trim().to_string()
                    };
                    let label = if entry.label.trim().is_empty() {
                        id.clone()
                    } else {
                        entry.label.trim().to_string()
                    };
                    let key_spec = if kind == "codex" {
                        None
                    } else {
                        lane_key_spec_for(entry, &id, &label)
                    };
                    let mut project_id = entry.project_id.trim().to_string();
                    if kind == "vertex" && project_id.is_empty() {
                        if let Some(LaneKeySource::CredentialsFile(p)) = key_spec.as_ref().map(|s| &s.source) {
                            project_id = eva_router::inspect_service_account_file(p, Some(&base::home_dir()))
                                .map_or_else(|_| String::new(), |m| m.project_id);
                        }
                    }
                    lanes.push(ConfiguredLane {
                        id,
                        label,
                        kind,
                        key_spec,
                        reach: LaneReach {
                            policy: Some(entry.lane_policy()),
                            legacy_local: false,
                            base_url: entry.base_url.trim().to_string(),
                            model: entry.model.trim().to_string(),
                            project_id,
                            location: entry.location.trim().to_string(),
                            thinking_level: entry.thinking_level.clone().unwrap_or_default(),
                            inline_key: inline_key(&entry.api_key),
                            bin: entry.bin.trim().to_string(),
                            timeout_secs: entry.timeout_secs.filter(|&secs| secs > 0),
                        },
                    });
                }
            } else if let Some(v) = parsed.models.as_ref().and_then(|m| m.tier1_vertex_adc.as_ref()) {
                if v.enabled {
                    let label = if !v.label.trim().is_empty() {
                        v.label.trim().to_string()
                    } else if !v.model.trim().is_empty() {
                        format!("Google Vertex AI ({})", v.model.trim())
                    } else {
                        "Google Vertex AI".to_string()
                    };
                    lanes.push(ConfiguredLane {
                        id: "tier1_vertex_adc".to_string(),
                        label,
                        kind: "vertex".to_string(),
                        key_spec: None,
                        reach: LaneReach {
                            model: v.model.trim().to_string(),
                            project_id: v.project_id.trim().to_string(),
                            location: v.location.trim().to_string(),
                            timeout_secs: v.timeout_secs.filter(|&secs| secs > 0),
                            ..LaneReach::default()
                        },
                    });
                }
            }
        if terminal && parsed.lanes.is_empty() {
            if let Some(m) = parsed.models {
                lanes.extend(front::preference::legacy(data_dir, m));
            }
        }
    }

    let settings_path = data_dir.join(settings_cmd::SETTINGS_FILE_NAME);
    let settings_has_vertex = if settings_vertex {
        true
    } else if settings_path.is_file() {
        let raw = fs::read_to_string(&settings_path).map_err(|e| {
            format!("Could not read settings file '{}': {e}", settings_path.display())
        })?;
        let parsed = toml::from_str::<MinimalSettingsFile>(&raw)
            .map_err(|e| settings_cmd::format_toml_parse_error(&settings_path, &raw, &e))?;
        parsed
            .model
            .provider
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("vertex"))
    } else {
        false
    };
    if settings_has_vertex && !lanes.iter().any(|l| l.kind == "vertex") {
        lanes.push(ConfiguredLane {
            id: "vertex".to_string(),
            label: "Google Vertex AI".to_string(),
            kind: "vertex".to_string(),
            key_spec: None,
            reach: LaneReach::default(),
        });
    }

    prefer_lasting_configured_google_lanes(&mut lanes);
    Ok(lanes)
}

pub(crate) fn load_configured_lanes(
    data_dir: &Path,
    settings_vertex: bool,
) -> Vec<ConfiguredLane> {
    try_load_configured_lanes(data_dir, settings_vertex).unwrap_or_default()
}




fn doctor_data_dir() -> PathBuf {
    settings_cmd::daemon_config_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(eva_data_dir)
}

/// The rows as they are for the agent alone. It does the work itself, so programs of other agents are
/// not missing, and it keeps its settings in a file of its own.
fn only_of_the_agent(rows: &mut Vec<DoctorRow>) {
    rows.retain(|row| row.id != "agents" && !row.id.starts_with("cli-"));
    // The whole Eva starts a model server herself. This program finds the person's own.
    for row in rows.iter_mut().filter(|row| row.id.starts_with("local-model") && row.fix.contains("eva serve")) {
        row.fix = "Start your model server again. eva endpoints shows which ones answer on this computer.".into();
    }
    let settings = settings_cmd::settings_path();
    if let Some(row) = rows.iter_mut().find(|row| row.id == "settings-file" && row.status == DoctorStatus::Ok) {
        if settings.is_file() {
            row.detail = settings.display().to_string();
        }
    }
}

/// Every row the doctor shows for `ids` (all checks when empty).
fn doctor_rows(ids: &[String], active: bool) -> Result<Vec<DoctorRow>, eva_doctor::DoctorError> {
    let settings = settings_cmd::load_settings(&settings_cmd::SettingsOverrides::default());
    let settings_trouble = settings.as_ref().err().cloned();
    let settings = settings.ok();
    let settings_vertex = settings
        .as_ref()
        .is_some_and(|s| s.provider.value == settings_cmd::Provider::Vertex);
    let data_dir = doctor_data_dir();
    let host = doctor_repair::host(&data_dir);
    let configured_lanes = load_configured_lanes(&data_dir, settings_vertex);
    let has_vertex_lane = configured_lanes
        .iter()
        .any(|l| l.kind == "vertex" && l.key_spec.is_none())
        || front::google::saved(&data_dir)
            .iter()
            .any(|l| l.key_spec.is_none());
    let lane_key_specs: Vec<LaneKeySpec> = configured_lanes
        .iter()
        .filter_map(|l| l.key_spec.clone())
        .collect();
    let lane_key_ids: Vec<String> = lane_key_specs
        .iter()
        .map(|spec| {
            let mut sanitized = String::with_capacity(spec.lane_id.len());
            for ch in spec.lane_id.chars() {
                if ch.is_ascii_alphanumeric() {
                    sanitized.push(ch.to_ascii_lowercase());
                } else if !sanitized.ends_with('-') {
                    sanitized.push('-');
                }
            }
            let trimmed = sanitized.trim_matches('-');
            if trimmed.is_empty() {
                "lane-key-lane".to_string()
            } else {
                format!("lane-key-{trimmed}")
            }
        })
        .collect();

    let want_google_signin = has_vertex_lane
        && (ids.is_empty() || ids.iter().any(|id| id == GOOGLE_SIGNIN_CHECK_ID));
    let want_lane_keys = !lane_key_specs.is_empty()
        && (ids.is_empty()
            || ids
                .iter()
                .any(|id| id == "lane-keys" || lane_key_ids.iter().any(|k| k == id)));
    let want_page_reading =
        ids.is_empty() || ids.iter().any(|id| id == PAGE_READING_CHECK_ID);
    let want_work_level = ids.is_empty() || ids.iter().any(|id| id == WORK_LEVEL_CHECK_ID);
    let asked_small_browser = cfg!(target_os = "macos") && ids.iter().any(|id| id == eva_plugins::headless::ROW);
    let want_small_browser = cfg!(target_os = "macos") && ids.is_empty() || asked_small_browser;

    let other_ids: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| {
            *id != PAGE_READING_CHECK_ID
                && *id != WORK_LEVEL_CHECK_ID
                && !(asked_small_browser && *id == eva_plugins::headless::ROW)
                && !(has_vertex_lane && *id == GOOGLE_SIGNIN_CHECK_ID)
                && !(!lane_key_specs.is_empty()
                    && (*id == "lane-keys" || lane_key_ids.iter().any(|k| k == id)))
        })
        .collect();

    let mut rows = if ids.is_empty() {
        eva_doctor::run(&host, Some(AGENT_DOCTOR_CHECKS), active)?
    } else if other_ids.is_empty()
        && (want_google_signin
            || want_lane_keys
            || want_page_reading
            || want_work_level
            || want_small_browser)
    {
        Vec::new()
    } else {
        let unknown: Vec<String> = other_ids
            .iter()
            .filter(|id| !AGENT_DOCTOR_CHECKS.contains(id))
            .map(|id| (*id).to_string())
            .collect();
        if !unknown.is_empty() {
            return Err(eva_doctor::DoctorError {
                unknown,
                known: AGENT_DOCTOR_CHECKS.to_vec(),
            });
        }
        eva_doctor::run(&host, Some(other_ids.as_slice()), active)?
    };

    only_of_the_agent(&mut rows);
    // `eva` and `eva run` read a second file, `settings.toml`, and stop when they cannot.
    if let (Some(why), Some(row)) = (settings_trouble, rows.iter_mut().find(|row| row.id == "settings-file" && row.status != DoctorStatus::Fail)) {
        *row = DoctorRow::new("settings-file", "Settings file", DoctorStatus::Fail, why, "Correct that file by hand, or delete it to go back to the usual settings.");
    }
    refine_local_model_doctor_rows(&data_dir, &mut rows);
    if want_small_browser {
        rows.extend(doctor_repair::small_browser(&eva_plugins::headless::setup(&data_dir), asked_small_browser));
    }

    let data_dir_for_level = data_dir.clone();
    let doctor_env = CliDoctorEnv::with_data_dir(data_dir);
    if want_google_signin {
        let first_model = google_signin::first_model_needing_google_signin(
            &data_dir_for_level,
            settings.as_ref(),
            &configured_lanes,
            &doctor_env,
        );
        let mut row = check_google_signin_for(&doctor_env, first_model.as_deref());
        record_doctor_google_signin_state(&data_dir_for_level, &row);
        let env_raw = env::var("GOOGLE_APPLICATION_CREDENTIALS").ok();
        redact_google_signin_row(&mut row, env_raw.as_deref(), &base::home_dir());
        rows.push(row);
    }
    if want_lane_keys {
        for (spec, row_id) in lane_key_specs.iter().zip(lane_key_ids.iter()) {
            if ids.is_empty()
                || ids.iter().any(|id| id == "lane-keys" || id == row_id)
            {
                rows.push(check_lane_key(&doctor_env, spec));
            }
        }
    }
    if want_page_reading {
        // Tests set `EVA_NO_FIXED_PATHS=1`: a page reader that happens to run on the test computer
        // (at the fixed address `LOCAL_PAGE_READER_URL`) must not change what the row says.
        let local_reader = if program_lookup::fixed_paths_disabled() {
            None
        } else {
            local_page_reader_on_this_computer(&rows)
        };
        rows.push(check_page_reading_agent(settings.as_ref(), local_reader));
    }


    if want_work_level {
        rows.push(check_work_level(&data_dir_for_level));
    }
    Ok(rows)
}

fn is_google_signin_expired(row: &DoctorRow) -> bool {
    row.id == GOOGLE_SIGNIN_CHECK_ID && matches!(row.status, DoctorStatus::Warn | DoctorStatus::Fail) && row.detail.contains("has run out")
}

/// Record only whether `eva doctor` proved personal Google sign-in ran out (never paths or secrets),
/// and clear the marker when doctor confirms sign-in works again.
fn record_doctor_google_signin_state(data_dir: &Path, row: &DoctorRow) {
    if is_google_signin_expired(row) {
        front::models::note_google_signin_expired(data_dir);
    } else if row.id == GOOGLE_SIGNIN_CHECK_ID && row.status == DoctorStatus::Ok {
        front::models::clear_google_signin_expired(data_dir);
    }
}

/// Scrub any raw or expanded `GOOGLE_APPLICATION_CREDENTIALS` path from a doctor row as defense in depth.
fn redact_google_signin_row(row: &mut DoctorRow, env_path: Option<&str>, home: &Path) {
    let Some(raw) = env_path.map(eva_router::clean_path_text).filter(|s| !s.is_empty()) else { return };
    let expanded = eva_router::expand_user_path(raw, Some(home));
    for field in [&mut row.detail, &mut row.fix] {
        *field = lanes_cmd::redact_file_path(std::mem::take(field), raw, &expanded);
    }
}

/// When Google sign-in has run out and `GOOGLE_APPLICATION_CREDENTIALS` holds a valid service
/// account file (and no working lasting Vertex lane exists yet), offer to use it with one yes.
/// Verifies the service account only after user confirmation, and never saves an unverified or
/// projectless service account.
fn offer_doctor_service_account<R: BufRead, W: Write>(
    data_dir: &Path, rows: &[DoctorRow], env_path: Option<&str>, home: &Path, reader: &mut R, out: &mut W,
) -> io::Result<bool> {
    offer_doctor_service_account_with(data_dir, rows, env_path, home, reader, out, &lanes_cmd::verify_service_account_file)
}

fn offer_doctor_service_account_with<R: BufRead, W: Write>(
    data_dir: &Path,
    rows: &[DoctorRow],
    env_path: Option<&str>,
    home: &Path,
    reader: &mut R,
    out: &mut W,
    verify_sa: &dyn Fn(&Path) -> Result<(), String>,
) -> io::Result<bool> {
    if !rows.iter().any(is_google_signin_expired) {
        return Ok(false);
    }
    Ok(lanes_cmd::run_env_service_account_offer(
        data_dir,
        env_path,
        home,
        &mut (&mut *reader, &mut *out),
        |(reader, out)| {
            write!(out, "\nGoogle sign-in has run out. Use the service account file in GOOGLE_APPLICATION_CREDENTIALS? [y/N]: ")?;
            out.flush()?;
            let mut line = String::new();
            Ok(reader.read_line(&mut line)? > 0 && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
        },
        |_, path| Ok(Some(verify_sa(&path))),
        |(_, out), msg, _| writeln!(out, "{msg}"),
        "saved",
    )?
    .is_some())
}

/// Title, what was found, and what helps. A model server or another program can have written these
/// words, and they must not steer the terminal.
fn doctor_words(row: &eva_doctor::Row) -> [String; 3] {
    [&row.title, &row.detail, &row.fix].map(|words| eva_tui::clean(words))
}

fn run_doctor(
    ids: &[String],
    active: bool,
    repair: Option<DoctorRepair>,
    json: bool,
    style: &Style,
) -> io::Result<ExitCode> {
    let mut rows = match doctor_rows(ids, active) {
        Ok(rows) => rows,
        Err(err) => return emit_error(&err.to_string(), json, 2),
    };
    let mut repairs = None;
    if let Some(DoctorRepair { dry_run }) = repair {
        let results = doctor_repair::repair_rows(&doctor_data_dir(), &rows, ids, dry_run, asking_off::started_by_eva());
        if results.iter().any(|r| r.outcome == eva_doctor::Outcome::Repaired) {
            // One repair can also solve what another check reported.
            rows = doctor_rows(ids, active).unwrap_or(rows);
        }
        if !json {
            doctor_repair::print_repairs(&results, dry_run, style)?;
        }
        repairs = Some(results);
    }

    let counts = eva_doctor::counts(&rows);
    let repair_failed = repairs
        .iter()
        .flatten()
        .any(|r| r.outcome == eva_doctor::Outcome::Failed);
    let ok = counts.fail == 0 && !repair_failed;

    if json {
        let out = DoctorOutput {
            checks: rows,
            counts,
            ok,
            repairs,
        };
        if print_json(&out)? != ExitCode::SUCCESS {
            return Ok(ExitCode::from(1));
        }
        return Ok(if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        });
    }

    if ids.is_empty() {
        by_window::out_row("Public beta: Eva works every day for her author, and things still change. Keep your work in Git and tell us what breaks.")?;
    }
    // Programs that are not here are one line together, unless the person asked for a check.
    let missing: Vec<_> = rows.iter().filter(|r| ids.is_empty() && r.id.starts_with("cli-") && r.status == DoctorStatus::Skip).map(|r| r.title.as_str()).collect();
    for row in &rows {
        if row.id.starts_with("cli-") && missing.contains(&row.title.as_str()) {
            if missing.first() == Some(&row.title.as_str()) {
                by_window::out_row(&format!("{} {:<20} {}", style.dim("[skip]"), "Not installed", missing.join(", ")))?;
            }
            continue;
        }
        let raw_mark = match row.status {
            DoctorStatus::Ok => "[ok]  ",
            DoctorStatus::Warn => "[warn]",
            DoctorStatus::Fail => "[fail]",
            DoctorStatus::Skip => "[skip]",
        };
        let mark = match row.status {
            DoctorStatus::Ok => style.green(raw_mark),
            DoctorStatus::Warn => style.yellow(raw_mark),
            DoctorStatus::Fail => style.red(raw_mark),
            DoctorStatus::Skip => style.dim(raw_mark),
        };
        let [title, detail, fix] = doctor_words(row);
        by_window::out_row(&format!("{mark} {title:<20} {detail}"))?;
        if !fix.is_empty() {
            by_window::out_row(&format!("       fix: {fix}"))?;
        }
        if row.repair.is_some() && repair.is_none() && !row.fix.contains("--fix") {
            let check = eva_doctor::repair::group_of(&row.id).unwrap_or(&row.id);
            by_window::out_row(&format!("       Eva can repair this: eva doctor {check} --fix"))?;
        }
    }

    if io::stdin().is_terminal() && repair.is_none() {
        let env_path = env::var("GOOGLE_APPLICATION_CREDENTIALS").ok();
        offer_doctor_service_account(&doctor_data_dir(), &rows, env_path.as_deref(), &base::home_dir(), &mut io::stdin().lock(), &mut io::stdout().lock())?;
    }

    out_line("")?;
    let counts_line = format!(
        "{} ok, {}, {} failed, {} skipped",
        counts.ok,
        plural(counts.warn, "warning", "warnings"),
        counts.fail,
        counts.skip
    );
    let verdict = if counts.fail == 0 && counts.warn == 0 {
        style.green(&format!("Nothing is broken. All checks passed ({counts_line})."))
    } else if counts.fail == 0 {
        style.yellow(&format!(
            "Nothing is broken. {} ({counts_line}).",
            plural(counts.warn, "warning", "warnings")
        ))
    } else {
        style.red(&format!(
            "Found {} ({counts_line}).",
            plural(counts.fail, "broken check", "broken checks")
        ))
    };
    by_window::out_row(&verdict)?;
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn refine_local_model_doctor_rows(data_dir: &Path, rows: &mut [DoctorRow]) {
    use eva_plugins::{Vault, VAULT_SERVICE};

    let config_path = data_dir.join(base::CONFIG_FILE_NAME);
    let Ok(raw) = fs::read_to_string(&config_path) else {
        return;
    };
    let Ok(parsed) = toml::from_str::<DaemonLanesFile>(&raw) else {
        return;
    };

    let mut targets: Vec<(String, String, Option<String>)> = Vec::new();
    let vault = base::CliVault::open(data_dir);
    for lane in &parsed.lanes {
        if !lane.enabled {
            continue;
        }
        let kind = lane.kind.trim().to_ascii_lowercase();
        if kind != "local" && kind != "openai" {
            continue;
        }
        if !is_loopback_url(&lane.base_url) {
            continue;
        }
        let key = if !lane.api_key_vault.trim().is_empty() {
            vault
                .get(VAULT_SERVICE, lane.api_key_vault.trim())
                .ok()
                .flatten()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else if !lane.api_key_env.trim().is_empty() {
            env::var(lane.api_key_env.trim())
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        targets.push((lane.id.clone(), lane.base_url.clone(), key));
    }

    let single = targets.len() == 1;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(2))
        .timeout_read(std::time::Duration::from_secs(2))
        .build();

    for (lane_id, base_url, api_key) in targets {
        let expected_row_id = if single {
            "local-model".to_string()
        } else {
            let mut sanitized = String::with_capacity(lane_id.len());
            for ch in lane_id.chars() {
                if ch.is_ascii_alphanumeric() {
                    sanitized.push(ch.to_ascii_lowercase());
                } else if !sanitized.ends_with('-') {
                    sanitized.push('-');
                }
            }
            let trimmed = sanitized.trim_matches('-');
            if trimmed.is_empty() {
                "local-model-lane".to_string()
            } else {
                format!("local-model-{trimmed}")
            }
        };

        let Some(row) = rows
            .iter_mut()
            .find(|r| r.id == expected_row_id && r.status == DoctorStatus::Warn)
        else {
            continue;
        };

        let trimmed = base_url.trim().trim_end_matches('/');
        let models_url = if trimmed.ends_with("/models") {
            trimmed.to_string()
        } else if trimmed.ends_with("/v1") {
            format!("{trimmed}/models")
        } else {
            format!("{trimmed}/v1/models")
        };
        let mut req = agent.get(&models_url);
        if let Some(key) = api_key.as_deref() {
            req = req.set("Authorization", &format!("Bearer {key}"));
        }
        match req.call() {
            Ok(resp) => {
                let mut names = Vec::new();
                if let Ok(doc) = resp.into_json::<serde_json::Value>() {
                    if let Some(arr) = doc.get("data").and_then(|d| d.as_array()) {
                        for item in arr {
                            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                                if !id.trim().is_empty() {
                                    names.push(id.trim().to_string());
                                }
                            }
                        }
                    }
                }
                let display_addr = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
                let detail = if names.is_empty() {
                    format!("Answering at {display_addr} (no models reported).")
                } else {
                    format!("Serving {} at {display_addr}.", names.join(", "))
                };
                *row = DoctorRow::ok(row.id.clone(), row.title.clone(), detail);
            }
            Err(ureq::Error::Status(401 | 403, _)) => {
                let (msg, fix) = (
                    base::SERVER_KEY_REQUIRED_MSG,
                    "Set EVA_ENDPOINT_KEY or configure the lane with `eva lanes add`.",
                );
                *row = DoctorRow::new(
                    row.id.clone(),
                    row.title.clone(),
                    DoctorStatus::Warn,
                    msg,
                    fix,
                );
            }
            Err(_) => {}
        }
    }
}

fn run_endpoints(
    address: Option<&str>,
    skip_port: Option<u16>,
    json: bool,
    style: &Style,
) -> io::Result<ExitCode> {
    let api_key = env::var(ENDPOINT_KEY_ENV).unwrap_or_default();
    if let Some(addr) = address {
        let effective_key = api_key;
        match eva_endpoints::probe(addr, &effective_key) {
            Ok(endpoint) => {
                if json {
                    return print_json(&endpoint);
                }
                print_endpoint_line(&endpoint, style)?;
                Ok(ExitCode::SUCCESS)
            }
            Err(err) => emit_error(&err.to_string(), json, 1),
        }
    } else {
        let result = eva_endpoints::scan(skip_port);
        if json {
            return print_json(&result);
        }

        if result.endpoints.is_empty() {
            out_line("No running model servers found on this machine.")?;
        } else {
            for endpoint in &result.endpoints {
                print_endpoint_line(endpoint, style)?;
            }
        }
        for hint in &result.hints {
            out_line(&format!("Note: {}", hint.text))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

fn print_endpoint_line(endpoint: &DescribedEndpoint, style: &Style) -> io::Result<()> {
    let kind = if endpoint.label.is_empty() {
        endpoint.kind.as_str()
    } else {
        endpoint.label.as_str()
    };
    let models = format_models(&endpoint.models, endpoint.auth);
    let context = format_context_window(&endpoint.models);
    out_line(&format!(
        "{}  {}  models: {}  context: {}",
        endpoint.base, kind, models, context
    ))?;
    for warning in &endpoint.warnings {
        out_line(&format!("  {}", style.yellow(&format!("warning: {warning}"))))?;
    }
    Ok(())
}

pub(crate) fn format_models(models: &[ModelInfo], auth: AuthState) -> String {
    if models.is_empty() {
        return match auth {
            AuthState::Required => base::SERVER_KEY_REQUIRED_MSG.to_string(),
            AuthState::Rejected => "none (API key rejected)".to_string(),
            AuthState::None | AuthState::Accepted => "none".to_string(),
        };
    }
    const MAX_SHOWN: usize = 3;
    let shown: Vec<&str> = models
        .iter()
        .take(MAX_SHOWN)
        .map(|m| m.id.as_str())
        .collect();
    if models.len() > MAX_SHOWN {
        format!("{} (+{} more)", shown.join(", "), models.len() - MAX_SHOWN)
    } else {
        shown.join(", ")
    }
}

fn format_context_window(models: &[ModelInfo]) -> String {
    let mut min_ctx: Option<u64> = None;
    let mut max_ctx: Option<u64> = None;
    for m in models {
        if let Some(ctx) = m.context {
            min_ctx = Some(min_ctx.map_or(ctx, |v| v.min(ctx)));
            max_ctx = Some(max_ctx.map_or(ctx, |v| v.max(ctx)));
        }
    }
    match (min_ctx, max_ctx) {
        (Some(lo), Some(hi)) if lo == hi => format!("{} tokens", format_commas(lo)),
        (Some(lo), Some(hi)) => format!("{}-{} tokens", format_commas(lo), format_commas(hi)),
        _ => "unknown".to_string(),
    }
}

pub(crate) fn format_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}











pub(crate) enum ConfirmError {
    NoTerminal(String),
    Io(String),
}

impl ConfirmError {
    pub(crate) fn message(&self) -> &str {
        match self {
            ConfirmError::NoTerminal(msg) | ConfirmError::Io(msg) => msg,
        }
    }

    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            ConfirmError::NoTerminal(_) => 2,
            ConfirmError::Io(_) => 1,
        }
    }
}

pub(crate) fn confirm_yes_no<R: BufRead>(
    prompt: &str,
    action: &str,
    is_tty: bool,
    json: bool,
    reader: &mut R,
) -> Result<bool, ConfirmError> {
    let no_terminal_msg = || {
        ConfirmError::NoTerminal(format!(
            "This command needs an answer and there is no terminal; pass --yes to {action} without asking."
        ))
    };
    if json && !is_tty {
        return Err(no_terminal_msg());
    }
    let mut err = io::stderr();
    err.write_all(prompt.as_bytes())
        .and_then(|_| err.flush())
        .map_err(|e| ConfirmError::Io(format!("Could not write prompt: {e}")))?;
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| ConfirmError::Io(format!("Could not read confirmation: {e}")))?;
    if n == 0 {
        if !is_tty {
            return Err(no_terminal_msg());
        }
        return Ok(false);
    }
    let trimmed = line.trim().to_ascii_lowercase();
    Ok(matches!(trimmed.as_str(), "y" | "yes"))
}

fn default_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let raw = env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("HOME").filter(|v| !v.is_empty()));
    #[cfg(not(windows))]
    let raw = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|v| !v.is_empty()));
    raw.map(PathBuf::from)
}

/// Resolve the default Eva data directory matching `eva_local::default_data_dir()` and `eva-daemon`.
///
/// Order:
/// 1. `EVA_HOME` when present and non-empty.
/// 2. `<home>/.eva-runtime` (unified with `eva-daemon` and `eva-control`).
/// 3. Backward-compatible fallback to `<home>/.eva` when `<home>/.eva-runtime` has neither
///    `integrations.json` nor `machines.json` while `<home>/.eva` does.
pub(crate) fn resolve_eva_data_dir(
    eva_home: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
) -> PathBuf {
    if let Some(dir) = eva_home.filter(|v| !v.to_string_lossy().trim().is_empty()) {
        return PathBuf::from(dir);
    }
    let Some(home) = home.filter(|p| !p.as_os_str().is_empty()) else {
        return PathBuf::from(".eva-runtime");
    };
    let runtime_dir = home.join(".eva-runtime");
    let legacy_dir = home.join(".eva");
    let runtime_has_store = runtime_dir.join(eva_plugins::STORE_FILE).is_file()
        || runtime_dir.join("machines.json").is_file();
    let legacy_has_store = legacy_dir.join(eva_plugins::STORE_FILE).is_file()
        || legacy_dir.join("machines.json").is_file();
    if !runtime_has_store && legacy_has_store {
        return legacy_dir;
    }
    runtime_dir
}

pub(crate) fn eva_data_dir() -> PathBuf {
    let eva_home = env::var_os("EVA_HOME");
    let home = default_home_dir();
    resolve_eva_data_dir(eva_home.as_deref(), home.as_deref())
}
















pub(crate) fn plural(count: usize, singular: &str, plural_word: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural_word}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct FakeDoctorEnv {
        gcloud_path: Option<String>,
        run_result: (Option<i32>, String),
    }

    impl eva_doctor::HostEnv for FakeDoctorEnv {
        fn os(&self) -> eva_doctor::Os {
            eva_doctor::Os::Linux
        }
        fn arch(&self) -> &str {
            "x86_64"
        }
        fn run(&self, _argv: &[&str], _timeout: Duration) -> (Option<i32>, String) {
            self.run_result.clone()
        }
        fn which(&self, name: &str) -> Option<String> {
            if name == "gcloud" {
                self.gcloud_path.clone()
            } else {
                None
            }
        }
        fn read_file(&self, _path: &Path) -> Option<String> {
            None
        }
        fn is_file(&self, _path: &Path) -> bool {
            false
        }
        fn listening(&self, _port: u16) -> bool {
            false
        }
        fn local_text(&self, _port: u16, _path: &str) -> String {
            String::new()
        }
        fn env_var(&self, _name: &str) -> Option<String> {
            None
        }
        fn home_dir(&self) -> Option<PathBuf> {
            None
        }
        fn data_dir(&self) -> PathBuf {
            PathBuf::from("/tmp/eva-doctor-fake")
        }
        fn ensure_writable(&self, _dir: &Path) -> bool {
            true
        }
        fn dir_mode(&self, _dir: &Path) -> Option<u32> {
            Some(0o700)
        }
        fn free_bytes(&self, _dir: &Path) -> Option<u64> {
            Some(10 * 1024 * 1024 * 1024)
        }
    }

    #[test]
    fn what_a_model_server_calls_itself_does_not_steer_the_terminal() {
        let row = eva_doctor::Row::new("models", "Models", DoctorStatus::Ok, "demo\x1b[2J\x1b]0;TAKEN\x07-32b", "eva\x1b[1A lanes");
        assert_eq!(doctor_words(&row), ["Models", "demo-32b", "eva lanes"]);
    }

    #[test]
    fn google_signin_check_reports_signed_in_without_leaking_token() {
        let secret = "ya29.fake-sentinel-token-never-print";
        let env = FakeDoctorEnv {
            gcloud_path: Some("/usr/bin/gcloud".to_string()),
            run_result: (Some(0), format!("{secret}\n")),
        };
        let row = check_google_signin(&env);
        assert_eq!(row.id, "google-signin");
        assert_eq!(row.title, "Google sign-in");
        assert_eq!(row.status, DoctorStatus::Ok);
        assert!(!row.detail.contains(secret));
        assert!(!row.fix.contains(secret));
    }

    #[test]
    fn google_signin_check_reports_expired_with_renew_command() {
        let env = FakeDoctorEnv {
            gcloud_path: Some("/usr/bin/gcloud".to_string()),
            run_result: (Some(1), "ERROR: Reauthentication is needed.".to_string()),
        };
        let row = check_google_signin(&env);
        assert_eq!(row.status, DoctorStatus::Warn);
        assert!(row.detail.to_ascii_lowercase().contains("run out"));
        assert!(row.fix.contains("gcloud auth application-default login"));
        assert!(row.fix.contains("--no-launch-browser"));
    }

    #[test]
    fn google_signin_check_reports_missing_gcloud() {
        let env = FakeDoctorEnv {
            gcloud_path: None,
            run_result: (None, String::new()),
        };
        let row = check_google_signin(&env);
        assert_eq!(row.status, DoctorStatus::Fail);
        assert!(row.detail.contains("gcloud"));
        assert!(row.fix.contains("gcloud auth application-default login"));
    }
















    #[test]
    fn agent_page_reading_check_uses_cli_wording() {
        let detected = check_page_reading_agent(None, Some(LOCAL_PAGE_READER_URL));
        assert_eq!(detected.id, PAGE_READING_CHECK_ID);
        assert_eq!(detected.status, DoctorStatus::Ok);
        assert!(detected.detail.contains("eva settings set web.reader_url"));
        assert!(!detected.detail.contains("eva-d"));
        assert!(!detected.detail.contains("eva service restart"));

        let fallback = check_page_reading_agent(None, None);
        assert_eq!(fallback.status, DoctorStatus::Ok);
        assert!(fallback.detail.contains("built-in page reader"));
        assert!(!fallback.detail.contains("eva-d"));
    }


    #[test]
    fn resolve_eva_data_dir_unifies_runtime_with_legacy_fallback() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = env::temp_dir().join(format!(
            "eva-cli-data-dir-{}-{nanos}",
            std::process::id()
        ));
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();

        // Explicit EVA_HOME always wins.
        let explicit = root.join("explicit-home");
        assert_eq!(
            resolve_eva_data_dir(Some(explicit.as_os_str()), Some(&home)),
            explicit
        );

        // Fresh home defaults to ~/.eva-runtime.
        assert_eq!(
            resolve_eva_data_dir(None, Some(&home)),
            home.join(".eva-runtime")
        );

        // Legacy fallback to ~/.eva when only ~/.eva holds integrations.json.
        fs::create_dir_all(home.join(".eva")).unwrap();
        fs::write(home.join(".eva").join(eva_plugins::STORE_FILE), "{}").unwrap();
        assert_eq!(resolve_eva_data_dir(None, Some(&home)), home.join(".eva"));

        // Once ~/.eva-runtime holds a store file, ~/.eva-runtime wins.
        fs::create_dir_all(home.join(".eva-runtime")).unwrap();
        fs::write(
            home.join(".eva-runtime").join(eva_plugins::STORE_FILE),
            "{}",
        )
        .unwrap();
        assert_eq!(
            resolve_eva_data_dir(None, Some(&home)),
            home.join(".eva-runtime")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn grouped_help_and_help_all_cover_every_subcommand() {
        let cmd = Cli::command();
        let listed: std::collections::BTreeSet<&str> = COMMAND_GROUPS
            .iter()
            .flat_map(|g| g.commands.iter().map(|c| c.name))
            .collect();
        let help_all = render_help_all();

        for sub in cmd.get_subcommands() {
            if sub.is_hide_set() {
                continue;
            }
            let name = sub.get_name();
            assert!(
                listed.contains(name),
                "subcommand '{name}' is missing from COMMAND_GROUPS"
            );
            assert!(
                GROUPED_COMMANDS_HELP.contains(&format!("  {name} ")),
                "subcommand '{name}' is missing from GROUPED_COMMANDS_HELP"
            );
            assert!(
                help_all.contains(&format!("  {name} ")),
                "subcommand '{name}' is missing from render_help_all()"
            );
        }

        for group in COMMAND_GROUPS {
            assert!(GROUPED_COMMANDS_HELP.contains(group.heading));
            for entry in group.commands {
                let lower = entry.summary.to_ascii_lowercase();
                for jargon in ["lane", "tier", "endpoint", "harness", "profile"] {
                    assert!(
                        !lower.contains(jargon),
                        "help summary for '{}' should avoid jargon '{jargon}': {}",
                        entry.name,
                        entry.summary
                    );
                }
            }
        }
    }


    #[test]
    fn configured_lanes_populate_key_spec_for_vertex_not_codex_and_read_secrets_env() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("eva.toml"),
            "\
[[lanes]]
id = \"g-key\"
kind = \"vertex\"
enabled = true
model = \"gemini-4-neon\"
api_key_env = \"DEMO_UNIT_VERTEX_KEY\"

[[lanes]]
id = \"g-adc\"
kind = \"vertex\"
enabled = true
project_id = \"demo-project\"
model = \"gemini-demo\"

[[lanes]]
id = \"cx\"
kind = \"codex\"
enabled = true
model = \"codex-demo\"
api_key_env = \"IGNORED_CODEX_KEY\"
",
        )
        .unwrap();
        let lanes = try_load_configured_lanes(dir.path(), false).unwrap();
        assert_eq!(lanes.len(), 3);
        assert!(matches!(
            lanes[0].key_spec.as_ref().map(|s| &s.source),
            Some(LaneKeySource::EnvVar(v)) if v == "DEMO_UNIT_VERTEX_KEY"
        ));
        assert!(lanes[1].key_spec.is_none());
        assert!(lanes[2].key_spec.is_none());

        fs::write(
            dir.path().join("secrets.env"),
            "# comment\nDEMO_UNIT_SECRET='demo-google-key-1'\n",
        )
        .unwrap();
        assert_eq!(
            env_or_secret(dir.path(), "DEMO_UNIT_SECRET").as_deref(),
            Some("demo-google-key-1")
        );
        assert_eq!(env_or_secret(dir.path(), "DEMO_UNIT_ABSENT"), None);
    }

    #[test]
    fn doctor_env_service_account_offer_only_prompts_on_expired_signin_and_hides_path() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let sa_dir = home.join("my keys");
        fs::create_dir_all(&sa_dir).unwrap();
        let sa_email = "demo-sa@demo-doc-proj.iam.gserviceaccount.com";
        fs::write(
            sa_dir.join("sa file.json"),
            format!(r#"{{"type":"service_account","project_id":"demo-doc-proj","client_email":"{sa_email}","token_uri":"https://oauth2.googleapis.com/token"}}"#),
        )
        .unwrap();
        let tilde_path = "~/my keys/sa file.json";

        let ok_rows = vec![DoctorRow::ok(GOOGLE_SIGNIN_CHECK_ID, "Google sign-in", "Working.")];
        let expired_rows = vec![DoctorRow::new(
            GOOGLE_SIGNIN_CHECK_ID,
            "Google sign-in",
            DoctorStatus::Warn,
            "Google sign-in has run out.",
            "Sign in again.",
        )];

        use std::sync::atomic::{AtomicBool, Ordering};

        // 1. Not expired -> no prompt and verifier is never called.
        let data = tmp.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let mut out = Vec::new();
        let checked = AtomicBool::new(false);
        assert!(!offer_doctor_service_account_with(&data, &ok_rows, Some(tilde_path), &home, &mut io::Cursor::new("y\n"), &mut out, &|_| {
            checked.store(true, Ordering::SeqCst);
            Ok(())
        }).unwrap());
        assert!(out.is_empty() && !checked.load(Ordering::SeqCst));

        // 2. Non-Google token_uri -> never offered and verifier is never called.
        let bad_sa = sa_dir.join("bad-uri.json");
        fs::write(&bad_sa, r#"{"type":"service_account","project_id":"demo-doc-proj","token_uri":"https://example.com/token"}"#).unwrap();
        let mut out = Vec::new();
        assert!(!offer_doctor_service_account_with(&data, &expired_rows, Some("~/my keys/bad-uri.json"), &home, &mut io::Cursor::new("y\n"), &mut out, &|_| {
            checked.store(true, Ordering::SeqCst);
            Ok(())
        }).unwrap());
        assert!(out.is_empty() && !checked.load(Ordering::SeqCst));

        // 3. Expired + default/skip (empty Enter) -> does not run verifier, does not save, and hides path in prompt.
        let mut out = Vec::new();
        assert!(!offer_doctor_service_account_with(&data, &expired_rows, Some(tilde_path), &home, &mut io::Cursor::new("\n"), &mut out, &|_| {
            checked.store(true, Ordering::SeqCst);
            Ok(())
        }).unwrap());
        let prompt = String::from_utf8(out).unwrap();
        assert!(prompt.contains("GOOGLE_APPLICATION_CREDENTIALS") && !prompt.contains("sa file.json") && !prompt.contains("my keys"), "{prompt}");
        assert!(!checked.load(Ordering::SeqCst), "must not verify service account before confirmation");
        assert!(!data.join("eva.toml").exists());

        // 4. Expired + yes with missing gcloud or invalid SA -> refuses before saving anything and hides path.
        for err_msg in [
            eva_router::GCLOUD_MISSING_FOR_SERVICE_ACCOUNT.to_string(),
            format!("invalid service account at {}", sa_dir.join("sa file.json").display()),
        ] {
            let mut out = Vec::new();
            let err_called = AtomicBool::new(false);
            assert!(!offer_doctor_service_account_with(&data, &expired_rows, Some(tilde_path), &home, &mut io::Cursor::new("y\n"), &mut out, &|_| {
                err_called.store(true, Ordering::SeqCst);
                Err(err_msg.clone())
            }).unwrap());
            let err_out = String::from_utf8(out).unwrap();
            assert!(err_called.load(Ordering::SeqCst));
            assert!(err_out.contains("Nothing was saved") && !err_out.contains("sa file.json") && !err_out.contains("my keys"), "{err_out}");
            assert!(!data.join("eva.toml").exists(), "failed check must not write eva.toml");
        }

        // 5. Expired + yes with passing verifier -> verifies then saves lane with tilde path and project_id, never leaks path or file metadata.
        let mut out = Vec::new();
        assert!(offer_doctor_service_account_with(&data, &expired_rows, Some(tilde_path), &home, &mut io::Cursor::new("y\n"), &mut out, &|p| {
            assert_eq!(p, sa_dir.join("sa file.json"));
            checked.store(true, Ordering::SeqCst);
            Ok(())
        }).unwrap());
        assert!(checked.load(Ordering::SeqCst));
        let saved_out = String::from_utf8(out).unwrap();
        assert!(!saved_out.contains("sa file.json") && !saved_out.contains("my keys") && !saved_out.contains(sa_email), "{saved_out}");
        let toml = fs::read_to_string(data.join("eva.toml")).unwrap();
        assert!(toml.contains("credentials_file = \"~/my keys/sa file.json\"") && toml.contains("demo-doc-proj") && !toml.contains(sa_email), "{toml}");

        // 6. Already has an enabled lasting lane -> does not prompt again.
        let mut out = Vec::new();
        assert!(!offer_doctor_service_account_with(&data, &expired_rows, Some(tilde_path), &home, &mut io::Cursor::new("y\n"), &mut out, &|_| unreachable!()).unwrap());
        assert!(out.is_empty());
    }

    #[test]
    fn doctor_google_signin_records_only_expiry_redacts_path_and_coordinates_with_first_screen() {
        struct EnvSaDoctorEnv {
            home: PathBuf,
            data: PathBuf,
            gac: String,
        }
        impl eva_doctor::HostEnv for EnvSaDoctorEnv {
            fn os(&self) -> eva_doctor::Os { eva_doctor::Os::Linux }
            fn arch(&self) -> &str { "x86_64" }
            fn run(&self, _argv: &[&str], _timeout: Duration) -> (Option<i32>, String) { (Some(1), "invalid_grant".into()) }
            fn which(&self, name: &str) -> Option<String> { (name == "gcloud").then(|| "/usr/bin/gcloud".into()) }
            fn read_file(&self, path: &Path) -> Option<String> { fs::read_to_string(path).ok() }
            fn is_file(&self, path: &Path) -> bool { path.is_file() }
            fn listening(&self, _port: u16) -> bool { false }
            fn local_text(&self, _port: u16, _path: &str) -> String { String::new() }
            fn env_var(&self, name: &str) -> Option<String> { (name == "GOOGLE_APPLICATION_CREDENTIALS").then(|| self.gac.clone()) }
            fn home_dir(&self) -> Option<PathBuf> { Some(self.home.clone()) }
            fn data_dir(&self) -> PathBuf { self.data.clone() }
            fn ensure_writable(&self, _dir: &Path) -> bool { true }
            fn dir_mode(&self, _dir: &Path) -> Option<u32> { Some(0o700) }
            fn free_bytes(&self, _dir: &Path) -> Option<u64> { Some(10 * 1024 * 1024 * 1024) }
        }

        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let data = tmp.path().join("data");
        fs::create_dir_all(home.join("my keys")).unwrap();
        fs::create_dir_all(&data).unwrap();
        let sa_email = "demo-sa@demo-doc-state.iam.gserviceaccount.com";
        let sa_file = home.join("my keys").join("sa file.json");
        fs::write(
            &sa_file,
            format!(r#"{{"type":"service_account","project_id":"demo-doc-state","client_email":"{sa_email}","token_uri":"https://oauth2.googleapis.com/token"}}"#),
        )
        .unwrap();
        let tilde_path = "~/my keys/sa file.json";
        let expanded_str = sa_file.to_string_lossy().into_owned();

        // 1. Not-saved / timeout rows never record expiration.
        for detail in [
            "No Google sign-in is saved on this computer.",
            "Timed out after 10 seconds; could not tell whether Google sign-in is working.",
        ] {
            record_doctor_google_signin_state(&data, &DoctorRow::new(GOOGLE_SIGNIN_CHECK_ID, "Google sign-in", DoctorStatus::Warn, detail, "Fix."));
        }
        assert!(!front::models::google_signin_expired_unoffered(&data));

        // 2. Real check_google_signin output uses clean env names only (never raw/expanded path or file metadata),
        //    and redact_google_signin_row still scrubs any unredacted path passed in.
        let fake_env = EnvSaDoctorEnv { home: home.clone(), data: data.clone(), gac: tilde_path.into() };
        let mut expired = check_google_signin(&fake_env);
        record_doctor_google_signin_state(&data, &expired);
        assert!(front::models::google_signin_expired_unoffered(&data));
        let real_json = serde_json::to_string(&expired).unwrap();
        assert!(
            expired.detail.contains("has run out")
                && expired.detail.contains("GOOGLE_APPLICATION_CREDENTIALS")
                && expired.fix.contains("--credentials-file"),
            "{real_json}"
        );
        for forbidden in [tilde_path, expanded_str.as_str(), "sa file.json", "my keys", "demo-doc-state", sa_email] {
            assert!(!real_json.contains(forbidden), "real check leaked {forbidden}: {real_json}");
        }
        redact_google_signin_row(&mut expired, Some(tilde_path), &home);
        assert_eq!(serde_json::to_string(&expired).unwrap(), real_json);

        let mut unredacted = DoctorRow::new(
            GOOGLE_SIGNIN_CHECK_ID,
            "Google sign-in",
            DoctorStatus::Warn,
            format!("Google sign-in has run out ({tilde_path})."),
            format!("Use {expanded_str}"),
        );
        redact_google_signin_row(&mut unredacted, Some(tilde_path), &home);
        let redacted_json = serde_json::to_string(&unredacted).unwrap();
        for forbidden in [tilde_path, expanded_str.as_str(), "sa file.json", "my keys"] {
            assert!(!redacted_json.contains(forbidden), "redaction leaked {forbidden}: {redacted_json}");
        }

        // 3. Declining in doctor suppresses the first-screen prompt even after another expired check.
        let mut out = Vec::new();
        assert!(!offer_doctor_service_account(&data, &[expired.clone()], Some(tilde_path), &home, &mut io::Cursor::new("n\n"), &mut out).unwrap());
        assert!(!front::models::google_signin_expired_unoffered(&data));
        record_doctor_google_signin_state(&data, &expired);
        assert!(!front::models::google_signin_expired_unoffered(&data));

        // 4. Doctor Ok clears the recorded state so a future expiration can arm again.
        record_doctor_google_signin_state(&data, &DoctorRow::ok(GOOGLE_SIGNIN_CHECK_ID, "Google sign-in", "Working."));
        record_doctor_google_signin_state(&data, &expired);
        assert!(front::models::google_signin_expired_unoffered(&data));
    }

    #[test]
    fn doctor_env_service_account_offer_refuses_unverified_projectless_service_account() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let data = tmp.path().join("data");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&data).unwrap();

        let incomplete_sa = home.join("no-project-sa.json");
        fs::write(
            &incomplete_sa,
            r#"{"type":"service_account","private_key":"made-up-unverified-key"}"#,
        )
        .unwrap();
        let expired_rows = vec![DoctorRow::new(
            GOOGLE_SIGNIN_CHECK_ID,
            "Google sign-in",
            DoctorStatus::Warn,
            "Google sign-in has run out.",
            "Sign in again.",
        )];

        let mut out = Vec::new();
        let saved = offer_doctor_service_account(
            &data,
            &expired_rows,
            Some("~/no-project-sa.json"),
            &home,
            &mut io::Cursor::new("y\n"),
            &mut out,
        )
        .unwrap();
        assert!(!saved, "expiry offer must not save an unverified/projectless service account");
        assert!(!data.join("eva.toml").exists(), "eva.toml must not be written with unverified data");
    }
}
