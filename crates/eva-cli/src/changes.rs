//! Which commands change Eva herself: her rules, settings, sign-ins, plugins, models or service. An
//! agent may not run them, however it came to them. Some write Eva's files without asking the
//! service, so the refusal is here as well as there.
use crate::{batteries::BatteriesAction, chatgpt_cmd::Action as ChatgptAction, lanes_cmd::LanesAction, mcp_cmd::McpAction, plugins_cmd::PluginsAction, settings_cmd::SettingsAction, Command};


pub(crate) const REFUSED: &str = "Nothing was changed. This command changes Eva, and one of her agents started it. Only a person does that: open a terminal yourself and run it there.";

/// Whether this command changes Eva. Every command is named, so that a new one has to be sorted.
/// `new_here` means that there is no Eva in this data folder yet.
pub(crate) fn changes_eva(command: &Command, new_here: bool) -> bool {
    let _ = new_here;
    match command {
        Command::Settings { action } => matches!(action, Some(SettingsAction::Set { .. } | SettingsAction::Unset { .. })),
        Command::Plugins { action } => !matches!(
            action,
            None | Some(PluginsAction::List | PluginsAction::Catalogue { .. } | PluginsAction::Tools { .. } | PluginsAction::Test { .. })
        ),
        Command::Batteries { action } => matches!(action, Some(BatteriesAction::Install { .. } | BatteriesAction::Remove { .. })),
        Command::Doctor { fix, dry_run, .. } => *fix && !dry_run,
        Command::Login(args) => !args.list,
        Command::Logout(_) => true,
        Command::Chatgpt { action } => matches!(action, Some(ChatgptAction::SignIn { .. } | ChatgptAction::SignOut { .. })),
        Command::Lanes { action } => !matches!(action, None | Some(LanesAction::List { .. } | LanesAction::Default { id: None, clear: false })),
        Command::Mcp { action } => matches!(action, McpAction::Add(_) | McpAction::Remove { .. }),
        Command::Native { action } => !matches!(action, None | Some(crate::native_cmd::Action::List)),
        Command::Judge(args) => args.action.as_ref().is_some_and(crate::judge_cmd::JudgeAction::changes),
        Command::Trust(args) => args.action.as_ref().is_some_and(crate::trust_cmd::TrustAction::changes),
        // These say no themselves, in words of their own.
        Command::Level(_) => false,
        Command::Forget(_) => false,
        // The service answers for these.
        // It adds a key that lets another computer in.
        Command::Update(_) => false,
        Command::Stop { .. } => true,
        Command::Sessions { clean, .. } => *clean,
        Command::Sculta { .. } | Command::Import { .. } | Command::Kits { .. } | Command::History(_) | Command::Endpoints { .. } | Command::Run(_) | Command::Chat { .. } | Command::Resume { .. } | Command::Usage(_) | Command::Version => false,
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    #[test]
    fn looking_at_eva_is_told_apart_from_changing_her() {
        let changes = |line: &str| super::changes_eva(&crate::Cli::try_parse_from(line.split(' ')).unwrap_or_else(|why| panic!("{line}: {why}")).command, false);
        for line in ["eva settings set a b", "eva plugins off github:demo search", "eva lanes off demo", "eva doctor --fix", "eva batteries install all", "eva mcp remove demo", "eva chatgpt sign-in", "eva chatgpt sign-out demo"] {
            assert!(changes(line), "{line}");
        }
        for line in [
            "eva settings", "eva plugins", "eva lanes", "eva doctor", "eva batteries",
            "eva sculta spec", "eva sculta build demo.sculta", "eva sculta build demo.sculta --replace",
            "eva run Hi", "eva history", "eva version", "eva chatgpt", "eva chatgpt models",
        ] {
            assert!(!changes(line), "{line}");
        }
    }
}

