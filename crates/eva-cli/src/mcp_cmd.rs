//! Pure-Rust MCP stdio server (`eva mcp serve`) exposing Eva workspace batteries and lazy
//! federated plugins (`eva-plugins` + `CustomMcpStore`).
//!
//! Strictly writes newline-delimited JSON-RPC 2.0 responses to stdout; all diagnostics go to
//! stderr so MCP stdio clients never see malformed frames.

use std::collections::BTreeMap;
use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::{Args, Subcommand};
use eva_harness::{ToolContext, Workspace};
use eva_kits::front_matter::skill_description;
use eva_mcp::server::{
    materialize_tool_result, serve_stdio, BoxFuture, McpResource, McpResourceContents,
    McpServerError, McpServerHandler, ServerContentBlock, ServerToolResult,
    DEFAULT_LARGE_OUTPUT_BYTES,
};
use eva_mcp::{
    ContentBlock, CustomMcpServer, CustomMcpStore, CustomMcpTransport, Limits, McpClient,
    McpToolDef, PluginConfig, SecretValue, ServerInfo, Timeouts, ToolAnnotations, TransportConfig,
};
use eva_plugins::access::{App, Caller, Says, Who};
use eva_plugins::sort::surely_reads;
use eva_plugins::{AccountView, PluginStore, ServiceReach};
use eva_webtools::{PageCache, DEFAULT_CACHE_CAPACITY, DEFAULT_CACHE_TTL, SEARCH_OFF};
use serde_json::{json, Value};

use crate::plugins_cmd::CliProgramLookup;
use crate::settings_cmd::{load_settings, SettingsOverrides};
use crate::eva_data_dir;

mod add;
pub(crate) mod visuals;
pub(crate) use add::opened;

#[derive(Subcommand)]
pub(crate) enum McpAction {
    /// Connect a tool server from a link, a command, a README's JSON or a name.
    Add(add::McpAddArgs),
    /// Remove a tool server you added.
    Remove {
        /// Name, label or ID of the server.
        name: String,
    },
    /// Serve read-only GitHub CLI checks for one saved login and repository.
    Github,
    /// Serve read-only inbox summaries for a single saved account.
    Inbox { provider: String },
    /// Serve read-only Notion CLI checks for one saved workspace and page.
    Notion,
    /// Run the installed NeptuneMemory server for one registered graph alias.
    Neptune,
    /// Give Eva's tools and connected plugins to another program over MCP (stdio).
    Serve(McpServeArgs),
    /// Serve local PNG and PDF creation, with optional AI images.
    Visuals {
        /// Offer AI images if the owner enabled an image provider for MCP.
        #[arg(long)]
        images: bool,
    },
}

#[derive(Args, Debug, Clone)]
pub(crate) struct McpServeArgs {
    /// Workspace directory to associate with MCP operations (defaults to current directory).
    #[arg(long)]
    pub(crate) workspace: Option<PathBuf>,

    /// Plugin accounts to federate (`all`, `none`, or one or more account IDs/names/services).
    #[arg(long = "plugins", value_name = "all|ID", num_args = 1.., value_delimiter = ',')]
    pub(crate) plugins: Vec<String>,








    /// Expose read-only operations only and refuse mutating tools.
    #[arg(long = "read-only")]
    pub(crate) read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PluginFilter {
    All,
    None,
    Selected(Vec<String>),
}

impl PluginFilter {
    fn from_args(raw: &[String]) -> Self {
        let cleaned: Vec<String> = raw
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if cleaned.is_empty() {
            return Self::All;
        }
        if cleaned.iter().any(|s| s.eq_ignore_ascii_case("all")) {
            return Self::All;
        }
        if cleaned.len() == 1 && cleaned[0].eq_ignore_ascii_case("none") {
            return Self::None;
        }
        Self::Selected(cleaned)
    }

    fn matches_account(&self, acc: &AccountView) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Selected(items) => items.iter().any(|q| {
                acc.id.eq_ignore_ascii_case(q)
                    || acc.name.eq_ignore_ascii_case(q)
                    || acc.label.eq_ignore_ascii_case(q)
                    || acc.service.eq_ignore_ascii_case(q)
            }),
        }
    }

    fn matches_custom(&self, srv: &CustomMcpServer) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Selected(items) => items.iter().any(|q| {
                srv.id.eq_ignore_ascii_case(q) || srv.name.eq_ignore_ascii_case(q)
            }),
        }
    }
}

#[derive(PartialEq)]
enum Connection {
    Account(Option<String>),
    Custom(Box<CustomMcpServer>),
}

const CHANGED: &str = "The connection changed. Load its tools again.";

struct LoadedFederated {
    connection: Connection,
    label: String,
    client: Arc<McpClient>,
    defs: BTreeMap<String, McpToolDef>,
}

/// Pure-Rust MCP server backing `eva mcp serve`.
pub(crate) struct EvaMcpServer {
    data_dir: PathBuf,
    workspace: PathBuf,
    plugin_filter: PluginFilter,
    read_only: bool,
    cache_dir: PathBuf,
    pages: Arc<PageCache>,
    federated: Mutex<BTreeMap<String, LoadedFederated>>,
}

impl EvaMcpServer {
    pub(crate) fn new(
        data_dir: PathBuf,
        workspace: PathBuf,
        plugins: &[String],
        read_only: bool,
    ) -> Self {
        let cache_dir = data_dir.join("mcp-cache");
        Self {
            data_dir,
            workspace,
            plugin_filter: PluginFilter::from_args(plugins),
            read_only,
            cache_dir,
            pages: Arc::new(PageCache::new(DEFAULT_CACHE_TTL, DEFAULT_CACHE_CAPACITY)),
            federated: Mutex::new(BTreeMap::new()),
        }
    }

    fn shutdown_all(&self) {
        if let Ok(mut guard) = self.federated.lock() {
            let drained: Vec<LoadedFederated> = std::mem::take(&mut *guard).into_values().collect();
            for item in drained {
                let _ = item.client.shutdown();
            }
        }
    }

    fn tool_defs(&self) -> Vec<McpToolDef> {
        let mut tools = vec![
            eva_mcp::visuals::definition(),
            tool_def(
                "eva_web_read",
                "Read a web page and return clean Markdown text with paging support.",
                json!({
                    "type": "object",
                    "properties": {
                        "url": {
                            "type": "string",
                            "description": "The http or https URL to fetch."
                        },
                        "offset": {
                            "type": "integer",
                            "minimum": 0,
                            "description": "Optional word offset for paging."
                        },
                        "max_words": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Optional maximum words to return."
                        }
                    },
                    "required": ["url"],
                    "additionalProperties": false
                }),
                true,
                false,
                true,
            ),
            tool_def(
                "eva_web_search",
                "Search the web and get titles, addresses, dates and short summaries. No key or account is needed. Read a result with eva_web_read.",
                json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Search query."
                        },
                        "recent": {
                            "type": "boolean",
                            "description": "True for news: only pages of about the past week."
                        },
                        "limit": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 20,
                            "description": "Optional maximum number of results."
                        }
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }),
                true,
                false,
                true,
            ),
            tool_def(
                "eva_skills_list",
                "List bundled Eva starter-kit skills and FreeHand battery skills.",
                json!({
                    "type": "object",
                    "properties": {
                        "kit": {
                            "type": "string",
                            "description": "Optional starter kit ID (or 'freehand') to filter by."
                        }
                    },
                    "additionalProperties": false
                }),
                true,
                false,
                false,
            ),
            tool_def(
                "eva_skills_read",
                "Read the full Markdown instructions of a bundled Eva or FreeHand skill.",
                json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Skill name (for example: eva-workspace) or '<kit>/<skill>'."
                        },
                        "kit": {
                            "type": "string",
                            "description": "Optional kit ID ('freehand' or a starter kit ID)."
                        }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }),
                true,
                false,
                false,
            ),
            tool_def(
                "eva_plugins_list",
                "List saved Eva plugin accounts and enabled custom MCP servers without exposing secrets.",
                json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
                true,
                false,
                false,
            ),
            tool_def(
                "eva_plugin_load",
                "Lazily start a connected Eva plugin or custom MCP server and return its tool definitions.",
                json!({
                    "type": "object",
                    "properties": {
                        "account": {
                            "type": "string",
                            "description": "Plugin account ID, name, service slug, or custom MCP server ID."
                        }
                    },
                    "required": ["account"],
                    "additionalProperties": false
                }),
                true,
                false,
                false,
            ),
            tool_def(
                "eva_plugin_call",
                "Invoke a tool on a connected Eva plugin or custom MCP server with vault secrets kept inside Eva.",
                json!({
                    "type": "object",
                    "properties": {
                        "account": {
                            "type": "string",
                            "description": "Plugin account ID, name, service slug, or custom MCP server ID."
                        },
                        "tool": {
                            "type": "string",
                            "description": "Tool name returned by eva_plugin_load."
                        },
                        "arguments": {
                            "type": "object",
                            "description": "JSON arguments object forwarded to the plugin tool."
                        }
                    },
                    "required": ["account", "tool"],
                    "additionalProperties": false
                }),
                self.read_only,
                false,
                true,
            ),
        ];

        if !self.read_only && eva_images::enabled(&self.data_dir, eva_images::Audience::Mcp) {
            tools.push(eva_mcp::visuals::image_definition());
        }
        if self.read_only {
            tools.retain(|t| t.is_reads_only_hint());
        }
        tools
    }


    fn materialize(&self, result: ServerToolResult) -> ServerToolResult {
        materialize_tool_result(&self.cache_dir, result, DEFAULT_LARGE_OUTPUT_BYTES)
            .unwrap_or_else(|err| ServerToolResult::error_text(format!("Failed to cache output: {err}")))
    }

    fn run_web_tool(&self, is_search: bool, args: Value) -> ServerToolResult {
        let Ok(settings) = load_settings(&SettingsOverrides::default()) else {
            return ServerToolResult::error_text(
                "Eva could not load web settings. Check settings.toml with `eva settings show`.",
            );
        };
        // Built for every call, so a changed setting counts at once. The pages stay in the cache.
        let config = crate::web_search_cmd::web_config(&settings);
        let wanted = if is_search { "search_web" } else { "read_page" };
        let built = eva_webtools::build_tools_with_cache(config, Arc::clone(&self.pages));
        let Some(tool) = built.into_iter().find(|tool| tool.name() == wanted) else {
            return ServerToolResult::error_text(SEARCH_OFF);
        };

        let ws = match Workspace::new(&self.workspace) {
            Ok(w) => w,
            Err(err) => {
                return ServerToolResult::error_text(format!("Invalid workspace folder: {err}"));
            }
        };
        let cancel = AtomicBool::new(false);
        let ctx = ToolContext { command_timeout_max: Duration::from_secs(30), output_limit: 64 * 1024, ..ToolContext::new(&ws, &cancel) };
        let output = tool.run(args, &ctx);
        let res = if output.is_error {
            ServerToolResult::error_text(output.content)
        } else {
            ServerToolResult::text(output.content)
        };
        self.materialize(res)
    }

    fn handle_skills_list(&self, args: &Value) -> ServerToolResult {
        let kit_filter = args
            .get("kit")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let mut items = Vec::new();

        if kit_filter.is_none() || kit_filter.is_some_and(|k| k.eq_ignore_ascii_case("freehand")) {
            for asset in own_skills() {
                if let Some(name) = asset
                    .rel_path
                    .strip_prefix("skills/")
                    .and_then(|p| p.strip_suffix("/SKILL.md"))
                {
                    let normalized = asset.content.replace("\r\n", "\n");
                    let desc = skill_description(name, &normalized, asset.rel_path)
                        .unwrap_or_else(|_| String::new());
                    items.push(json!({
                        "kit": "freehand",
                        "name": name,
                        "description": desc,
                        "uri": format!("eva://skills/freehand/{name}")
                    }));
                }
            }
        }

        for kit in eva_kits::list_kits() {
            if let Some(filter) = kit_filter {
                if !kit.id.eq_ignore_ascii_case(filter) {
                    continue;
                }
            }
            for skill in kit.skills {
                items.push(json!({
                    "kit": kit.id,
                    "name": skill.name,
                    "description": skill.description,
                    "uri": format!("eva://skills/{}/{}", kit.id, skill.name)
                }));
            }
        }

        match ServerToolResult::json(&json!({ "skills": items })) {
            Ok(res) => res,
            Err(err) => ServerToolResult::error_text(err.message),
        }
    }

    fn handle_skills_read(&self, args: &Value) -> ServerToolResult {
        let Some(raw_name) = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return ServerToolResult::error_text("Missing required string argument 'name'.");
        };

        let explicit_kit = args
            .get("kit")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let (kit_hint, skill_name) = if let Some((k, s)) = raw_name.split_once('/') {
            (Some(k.trim()), s.trim())
        } else {
            (explicit_kit, raw_name)
        };

        if kit_hint.is_none() || kit_hint.is_some_and(|k| k.eq_ignore_ascii_case("freehand")) {
            let skill_rel = format!("skills/{skill_name}/SKILL.md");
            let cmd_rel = format!("commands/{skill_name}.md");
            if let Some(asset) = own_skills()
                .iter()
                .find(|a| a.rel_path == skill_rel || a.rel_path == cmd_rel)
            {
                return ServerToolResult::text(asset.content.replace("\r\n", "\n"));
            }
        }

        if let Some(kit_id) = kit_hint {
            if !kit_id.eq_ignore_ascii_case("freehand") {
                match eva_kits::load_skill(kit_id, skill_name) {
                    Ok(data) => {
                        if let Some(body) = data.files.get("SKILL.md") {
                            return ServerToolResult::text(body.clone());
                        }
                        let joined: String = data
                            .files
                            .iter()
                            .map(|(k, v)| format!("# {k}\n\n{v}"))
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        return ServerToolResult::text(joined);
                    }
                    Err(err) => return ServerToolResult::error_text(err.to_string()),
                }
            }
        } else {
            for kit in eva_kits::list_kits() {
                if let Ok(data) = eva_kits::load_skill(&kit.id, skill_name) {
                    if let Some(body) = data.files.get("SKILL.md") {
                        return ServerToolResult::text(body.clone());
                    }
                }
            }
        }

        ServerToolResult::error_text(format!(
            "Skill '{raw_name}' was not found. Call eva_skills_list to see available skills."
        ))
    }

    fn handle_plugins_list(&self) -> ServerToolResult {
        let mut plugins_out = Vec::new();

        match PluginStore::open_default(&self.data_dir) {
            Ok(store) => {
                if let Ok(accounts) = store.list_accounts(None) {
                    for acc in accounts {
                        // Eva cannot tell which agent asks here, so an app of some agents is left out.
                        if !self.plugin_filter.matches_account(&acc) || !acc.open_to_programs() {
                            continue;
                        }
                        let entry = acc.entry(store.catalog());
                        if entry.is_some_and(|e| {
                            matches!(e.reach(acc.read_only), ServiceReach::NotAToolServer)
                        }) {
                            continue;
                        }
                        let enabled_harnesses: Vec<String> = acc
                            .enabled
                            .harnesses
                            .iter()
                            .filter_map(|(k, v)| (*v).then(|| k.clone()))
                            .collect();
                        plugins_out.push(json!({
                            "source": "plugin",
                            "id": acc.id,
                            "name": acc.name,
                            "label": acc.label,
                            "service": acc.service,
                            "service_label": acc.service_label,
                            "ready": acc.ready,
                            "read_only": acc.read_only,
                            "allowed_tools": acc.allowed_tools,
                            "enabled_harnesses": enabled_harnesses,
                        }));
                    }
                }
            }
            Err(err) => {
                return ServerToolResult::error_text(format!(
                    "Could not open plugin store: {err}"
                ));
            }
        }

        let custom_store = CustomMcpStore::new(&self.data_dir);
        if let Ok(servers) = custom_store.list() {
            for srv in servers {
                if !srv.enabled || !self.plugin_filter.matches_custom(&srv) {
                    continue;
                }
                let transport_kind = match srv.transport {
                    CustomMcpTransport::Stdio { .. } => "stdio",
                    CustomMcpTransport::Http { .. } => "http",
                };
                plugins_out.push(json!({
                    "source": "custom_mcp",
                    "id": srv.id,
                    "name": srv.name,
                    "transport": transport_kind,
                    "enabled": srv.enabled,
                    "approved_command": srv.approved_command,
                    "ready": matches!(srv.transport, CustomMcpTransport::Http { .. }) || srv.approved_command,
                    "read_only": self.read_only,
                }));
            }
        }

        match ServerToolResult::json(&json!({
            "read_only_server": self.read_only,
            "plugins": plugins_out,
        })) {
            Ok(res) => res,
            Err(err) => ServerToolResult::error_text(err.message),
        }
    }

    // A name can be reused after a disconnect. Never reuse the previous process
    // or send a pending call to a different account behind the same name.
    fn cached_tools(&self, key: &str, connection: &Connection, label: &str, app: Option<&App>) -> Result<Option<Value>, String> {
        let mut guard = self.federated.lock().map_err(|_| "Plugin state lock poisoned.".to_string())?;
        let Some(existing) = guard.get(key) else { return Ok(None) };
        if &existing.connection == connection {
            return Ok(Some(format_federated_tools(label, app, &existing.defs)));
        }
        let old = guard.remove(key);
        drop(guard);
        if let Some(old) = old {
            let _ = old.client.shutdown();
        }
        Err(CHANGED.to_string())
    }

    fn resolve_and_load_federated(&self, query: &str) -> Result<(String, Value), String> {
        let needle = query.trim();
        if needle.is_empty() {
            return Err("Missing required string argument 'account'.".to_string());
        }

        // 1. Try eva-plugins account first.
        let store = PluginStore::open_default(&self.data_dir).map_err(|e| e.to_string())?;
        let matched_account = match crate::plugins_cmd::find_account_any(&store, needle) {
            Ok(acc) if self.plugin_filter.matches_account(&acc) && acc.open_to_programs() => Some(acc),
            _ => None,
        };

        if let Some(acc) = matched_account {
            let key = format!("plugin:{}", acc.id);
            let app = store.app(&acc.id).map_err(|e| e.to_string())?;
            if !app.account.open_to_programs() || app.account.native_revision != acc.native_revision {
                return Err(CHANGED.to_string());
            }
            let connection = Connection::Account(acc.native_revision);
            if let Some(tools) = self.cached_tools(&key, &connection, &acc.name, Some(&app))? {
                return Ok((key, tools));
            }

            let config = store
                .mcp_config(&acc.id, &CliProgramLookup)
                .map_err(|e| e.to_string())?;
            let client = Arc::new(McpClient::connect(&config).map_err(|err| {
                format!(
                    "Could not start plugin '{}' ({}): {}",
                    acc.name, acc.service_label, err.about(&acc.service_label)
                )
            })?);
            let defs_vec = match client.list_tools() {
                Ok(d) => d,
                Err(err) => {
                    let _ = client.shutdown();
                    return Err(format!(
                        "Could not list tools for plugin '{}' ({}): {}",
                        acc.name, acc.service_label, err.about(&acc.service_label)
                    ));
                }
            };
            let app = store.saw_tools(&acc.id, &defs_vec).map_err(|e| {
                let _ = client.shutdown();
                e.to_string()
            })?;
            if !app.account.open_to_programs() || connection != Connection::Account(app.account.native_revision.clone()) {
                let _ = client.shutdown();
                return Err(CHANGED.to_string());
            }
            let defs = defs_vec.into_iter().map(|def| (def.name.clone(), def)).collect();
            let payload = format_federated_tools(&acc.name, Some(&app), &defs);
            let mut guard = self
                .federated
                .lock()
                .map_err(|_| "Plugin state lock poisoned.".to_string())?;
            guard.insert(
                key.clone(),
                LoadedFederated {
                    connection,
                    label: acc.name,
                    client,
                    defs,
                },
            );
            return Ok((key, payload));
        }

        // 2. Try enabled CustomMcpStore server.
        let custom_store = CustomMcpStore::new(&self.data_dir);
        let servers = custom_store.list().map_err(|e| e.to_string())?;
        let matched_custom = servers.into_iter().find(|s| {
            s.enabled
                && self.plugin_filter.matches_custom(s)
                && (s.id.eq_ignore_ascii_case(needle) || s.name.eq_ignore_ascii_case(needle))
        });

        let Some(srv) = matched_custom else {
            return Err(format!(
                "No enabled plugin or custom MCP server matching '{needle}'. Call eva_plugins_list to see available plugins."
            ));
        };

        let key = format!("custom:{}", srv.id);
        let connection = Connection::Custom(Box::new(srv.clone()));
        if let Some(tools) = self.cached_tools(&key, &connection, &srv.id, None)? {
            return Ok((key, tools));
        }

        let config = custom_server_to_plugin_config(&srv)?;
        let client = Arc::new(McpClient::connect(&config).map_err(|err| {
            format!("Could not connect to custom MCP server '{}': {err}", srv.id)
        })?);
        let defs_vec = match client.list_tools() {
            Ok(d) => d,
            Err(err) => {
                let _ = client.shutdown();
                return Err(format!(
                    "Could not list tools for custom MCP server '{}': {err}",
                    srv.id
                ));
            }
        };
        let mut defs = BTreeMap::new();
        for def in defs_vec {
            defs.insert(def.name.clone(), def);
        }
        let payload = format_federated_tools(&srv.id, None, &defs);
        let mut guard = self
            .federated
            .lock()
            .map_err(|_| "Plugin state lock poisoned.".to_string())?;
        guard.insert(
            key.clone(),
            LoadedFederated {
                connection,
                label: srv.id,
                client,
                defs,
            },
        );
        Ok((key, payload))
    }

    fn handle_plugin_load(&self, args: &Value) -> ServerToolResult {
        let Some(account) = args
            .get("account")
            .or_else(|| args.get("plugin"))
            .or_else(|| args.get("id"))
            .and_then(Value::as_str)
        else {
            return ServerToolResult::error_text("Missing required string argument 'account'.");
        };
        match self.resolve_and_load_federated(account) {
            Ok((_key, payload)) => match ServerToolResult::json(&payload) {
                Ok(res) => self.materialize(res),
                Err(err) => ServerToolResult::error_text(err.message),
            },
            Err(msg) => ServerToolResult::error_text(msg),
        }
    }

    /// Why this call may not run. What the person chose is read again for every call. A server from
    /// the older list of own MCP servers has no such choice.
    fn refuses(&self, key: &str, loaded: &LoadedFederated, def: &McpToolDef, arguments: &Value) -> Option<String> {
        let label = &loaded.label;
        let app = match key.strip_prefix("plugin:") {
            Some(id) => match PluginStore::open_default(&self.data_dir).and_then(|store| store.app(id)) {
                Ok(app) if loaded.connection == Connection::Account(app.account.native_revision.clone()) => Some(app),
                Ok(_) => return Some(CHANGED.into()),
                Err(err) => return Some(err.to_string()),
            },
            None => {
                let Connection::Custom(saved) = &loaded.connection else { return Some(CHANGED.into()) };
                if !CustomMcpStore::new(&self.data_dir).list().is_ok_and(|servers| servers.contains(saved)) {
                    return Some(CHANGED.into());
                }
                None
            }
        };
        if self.read_only && !surely_reads(service_of(app.as_ref()), def) {
            return Some(format!("Refused in read-only mode: '{}' of plugin '{label}' may do more than read.", def.name));
        }
        let answer = app?.decide(def, arguments, &self.workspace, &Caller { who: Who::Outside, only_reads: self.read_only });
        (answer.says != Says::Allow).then_some(answer.why)
    }

    fn handle_plugin_call(&self, args: &Value) -> ServerToolResult {
        let Some(account) = args
            .get("account")
            .or_else(|| args.get("plugin"))
            .or_else(|| args.get("id"))
            .and_then(Value::as_str)
        else {
            return ServerToolResult::error_text("Missing required string argument 'account'.");
        };
        let Some(tool_name) = args
            .get("tool")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return ServerToolResult::error_text("Missing required string argument 'tool'.");
        };
        let tool_args = match args.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => {
                return ServerToolResult::error_text("Argument 'arguments' must be a JSON object.");
            }
        };

        let key = match self.resolve_and_load_federated(account) {
            Ok((k, _)) => k,
            Err(msg) => return ServerToolResult::error_text(msg),
        };

        let (client, label) = {
            let guard = match self.federated.lock() {
                Ok(g) => g,
                Err(_) => return ServerToolResult::error_text("Plugin state lock poisoned."),
            };
            let Some(loaded) = guard.get(&key) else {
                return ServerToolResult::error_text("Plugin could not be loaded.");
            };
            let Some(def) = loaded.defs.get(tool_name) else {
                return ServerToolResult::error_text(format!(
                    "Plugin '{}' does not offer a tool named '{tool_name}'.",
                    loaded.label
                ));
            };
            if let Some(reason) = self.refuses(&key, loaded, def, &tool_args) {
                return ServerToolResult::error_text(reason);
            }
            (Arc::clone(&loaded.client), loaded.label.clone())
        };

        match client.call_tool(tool_name, tool_args, None, None) {
            Ok(call_res) => {
                let server_res = convert_call_tool_result(call_res);
                self.materialize(server_res)
            }
            Err(err) => ServerToolResult::error_text(format!(
                "Plugin '{label}' tool '{tool_name}' failed: {err}"
            )),
        }
    }
}

impl Drop for EvaMcpServer {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

impl McpServerHandler for EvaMcpServer {
    fn server_info(&self) -> ServerInfo {
        ServerInfo {
            name: "eva".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }
    }

    fn instructions(&self) -> Option<String> {
        let mode = if self.read_only {
            " Running in read-only mode."
        } else {
            ""
        };
        Some(format!(
            "Use eva_create_visual for charts, pictures and PDFs. Use eva_plugins_list to discover shared connections even outside this folder, then eva_plugin_load and eva_plugin_call. Credentials stay in Eva.{mode}"
        ))
    }

    fn list_tools(&self) -> BoxFuture<'_, Result<Vec<McpToolDef>, McpServerError>> {
        let defs = self.tool_defs();
        Box::pin(std::future::ready(Ok(defs)))
    }

    fn call_tool(
        &self,
        name: String,
        arguments: Value,
    ) -> BoxFuture<'_, Result<ServerToolResult, McpServerError>> {
        let res = self.dispatch_tool(&name, arguments);
        Box::pin(std::future::ready(res))
    }

    fn list_resources(&self) -> BoxFuture<'_, Result<Vec<McpResource>, McpServerError>> {
        let mut resources = Vec::new();
        for asset in own_skills() {
            if let Some(name) = asset
                .rel_path
                .strip_prefix("skills/")
                .and_then(|p| p.strip_suffix("/SKILL.md"))
            {
                let normalized = asset.content.replace("\r\n", "\n");
                let desc = skill_description(name, &normalized, asset.rel_path).ok();
                resources.push(McpResource {
                    uri: format!("eva://skills/freehand/{name}"),
                    name: name.to_string(),
                    title: Some(format!("FreeHand skill: {name}")),
                    description: desc,
                    mime_type: Some("text/markdown".to_string()),
                });
            }
        }
        Box::pin(std::future::ready(Ok(resources)))
    }

    fn read_resource(
        &self,
        uri: String,
    ) -> BoxFuture<'_, Result<Vec<McpResourceContents>, McpServerError>> {
        if let Some(rest) = uri.strip_prefix("eva://skills/freehand/") {
            let rel = format!("skills/{rest}/SKILL.md");
            if let Some(asset) = own_skills()
                .iter()
                .find(|a| a.rel_path == rel)
            {
                return Box::pin(std::future::ready(Ok(vec![McpResourceContents::text(
                    uri,
                    "text/markdown",
                    asset.content.replace("\r\n", "\n"),
                )])));
            }
        }
        if let Some(rest) = uri.strip_prefix("eva://skills/") {
            if let Some((kit_id, skill_name)) = rest.split_once('/') {
                if let Ok(data) = eva_kits::load_skill(kit_id, skill_name) {
                    if let Some(body) = data.files.get("SKILL.md") {
                        return Box::pin(std::future::ready(Ok(vec![McpResourceContents::text(
                            uri,
                            "text/markdown",
                            body.clone(),
                        )])));
                    }
                }
            }
        }
        Box::pin(std::future::ready(Err(McpServerError::resource_not_found(
            &uri,
        ))))
    }
}

impl EvaMcpServer {
    fn dispatch_tool(&self, name: &str, args: Value) -> Result<ServerToolResult, McpServerError> {

        match name {
            eva_images::NAME if !self.read_only => Ok(eva_mcp::visuals::image_reply(&self.data_dir, &args)),
            eva_mcp::visuals::NAME => Ok(eva_mcp::visuals::reply(&args)),
            "eva_web_read" => Ok(self.run_web_tool(false, args)),
            "eva_web_search" => Ok(self.run_web_tool(true, args)),
            "eva_skills_list" => Ok(self.handle_skills_list(&args)),
            "eva_skills_read" => Ok(self.handle_skills_read(&args)),
            "eva_plugins_list" => Ok(self.handle_plugins_list()),
            "eva_plugin_load" => Ok(self.handle_plugin_load(&args)),
            "eva_plugin_call" => Ok(self.handle_plugin_call(&args)),
            other => Err(McpServerError::method_not_found(format!(
                "Unknown tool: {other}"
            ))),
        }
    }
}

pub(crate) fn run_mcp(action: McpAction, json: bool) -> io::Result<ExitCode> {
    match action {
        McpAction::Add(args) => add::run(args, json),
        McpAction::Remove { name } => add::remove(&name, json),
        McpAction::Serve(args) => run_mcp_serve(args),
        McpAction::Visuals { images } => visuals::serve(images),
        McpAction::Inbox { provider } => crate::vendor_mcp::inbox(&provider),
        McpAction::Github => crate::vendor_mcp::github(),
        McpAction::Notion => crate::vendor_mcp::notion(),
        McpAction::Neptune => eva_plugins::neptune::serve(),
    }
}


/// They are about the page, the runs and the memory, so the agent alone has none.
fn own_skills() -> &'static [eva_kits::FreehandBatteryAsset] {
    &[]
}


fn run_mcp_serve(args: McpServeArgs) -> io::Result<ExitCode> {
    let workspace = match args.workspace {
        Some(dir) => dir,
        None => env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    let data_dir = eva_data_dir();
    let server = EvaMcpServer::new(data_dir, workspace, &args.plugins, args.read_only);

    let stdin = io::stdin();
    let stdout = io::stdout();
    let res = serve_stdio(&server, stdin.lock(), stdout.lock());
    server.shutdown_all();

    match res {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(err) => {
            let _ = writeln!(io::stderr(), "MCP server error: {err}");
            Ok(ExitCode::from(1))
        }
    }
}

pub(crate) fn tool_def(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    destructive: bool,
    open_world: bool,
) -> McpToolDef {
    McpToolDef {
        name: name.to_string(),
        title: None,
        description: Some(description.to_string()),
        input_schema,
        annotations: Some(ToolAnnotations {
            title: None,
            read_only_hint: Some(read_only),
            destructive_hint: Some(destructive),
            idempotent_hint: Some(read_only),
            open_world_hint: Some(open_world),
        }),
    }
}

fn service_of(app: Option<&App>) -> &str {
    app.map_or("", |app| &app.account.service)
}

/// The tools of a plugin, without those that are off. A server from the older list has no `app`.
fn format_federated_tools(account: &str, app: Option<&App>, defs: &BTreeMap<String, McpToolDef>) -> Value {
    let tools: Vec<Value> = defs
        .values()
        .filter(|d| app.is_none_or(|app| app.shows(d)))
        .map(|d| {
            json!({
                "name": d.name,
                "title": d.title,
                "description": d.description,
                "read_only": surely_reads(service_of(app), d),
                "input_schema": d.input_schema,
            })
        })
        .collect();
    json!({
        "account": account,
        "source": if app.is_some() { "plugin" } else { "custom_mcp" },
        "read_only": app.is_some_and(|app| app.account.read_only),
        "tools": tools,
    })
}

pub(crate) fn custom_server_to_plugin_config(srv: &CustomMcpServer) -> Result<PluginConfig, String> {
    let transport = match &srv.transport {
        CustomMcpTransport::Stdio {
            command,
            args,
            env_keys,
        } => {
            if !srv.approved_command {
                return Err(format!(
                    "Custom MCP server '{}' requires explicit command approval before it can run.",
                    srv.id
                ));
            }
            let mut secret_env = BTreeMap::new();
            for key in env_keys {
                if let Ok(val) = env::var(key) {
                    if !val.is_empty() {
                        secret_env.insert(key.clone(), SecretValue::new(val));
                    }
                }
            }
            TransportConfig::Stdio {
                command: command.clone(),
                args: args.clone(),
                env: BTreeMap::new(),
                secret_env,
            }
        }
        CustomMcpTransport::Http { url } => TransportConfig::Http {
            url: url.clone(),
            headers: BTreeMap::new(),
            secret_headers: BTreeMap::new(),
        },
    };

    Ok(PluginConfig {
        id: srv.id.clone(),
        summary: srv.notes.clone(),
        known_tool_count: None,
        transport,
        timeouts: Timeouts::default(),
        limits: Limits::default(),
        hidden: Vec::new(),
    })
}

fn convert_call_tool_result(res: eva_mcp::CallToolResult) -> ServerToolResult {
    let mut blocks = Vec::with_capacity(res.content.len());
    for item in res.content {
        match item {
            ContentBlock::Text(text) => blocks.push(ServerContentBlock::Text { text }),
            ContentBlock::Image { mime_type } => blocks.push(ServerContentBlock::Text {
                text: format!(
                    "[image content ({})]",
                    mime_type.as_deref().unwrap_or("image/*")
                ),
            }),
            ContentBlock::Audio { mime_type } => blocks.push(ServerContentBlock::Text {
                text: format!(
                    "[audio content ({})]",
                    mime_type.as_deref().unwrap_or("audio/*")
                ),
            }),
            ContentBlock::Resource {
                uri,
                mime_type,
                text,
            } => blocks.push(ServerContentBlock::Resource {
                resource: McpResourceContents {
                    uri: uri.unwrap_or_default(),
                    mime_type,
                    text,
                    blob: None,
                },
            }),
            ContentBlock::ResourceLink {
                uri,
                name,
                mime_type,
            } => blocks.push(ServerContentBlock::ResourceLink {
                uri,
                name,
                description: None,
                mime_type,
            }),
            ContentBlock::Other { kind } => blocks.push(ServerContentBlock::Text {
                text: format!("[unsupported content block: {kind}]"),
            }),
        }
    }
    if blocks.is_empty() {
        blocks.push(ServerContentBlock::Text {
            text: String::new(),
        });
    }
    ServerToolResult::with_blocks(blocks, res.is_error)
}



#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn image_calls_require_a_current_mcp_grant_and_a_writable_server() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().to_path_buf();
        let server = EvaMcpServer::new(dir.clone(), dir.clone(), &[], false);
        let read_only = EvaMcpServer::new(dir.clone(), dir.clone(), &[], true);
        let listed = |s: &EvaMcpServer| eva_mcp::block_on(s.list_tools()).unwrap()
            .into_iter().any(|t| t.name == eva_images::NAME);
        assert!(!listed(&server));
        let grant = eva_images::Choice {
            model: eva_images::Model::Automatic, mcp: true, ..Default::default()
        };
        let mut saved = eva_images::save(&dir, grant, None, None).unwrap();
        assert!(listed(&server));
        assert!(!listed(&read_only));
        let args = json!({"prompt":"A pear"});
        assert!(read_only.dispatch_tool(eva_images::NAME, args.clone()).is_err());
        saved.mcp = false;
        eva_images::save(&dir, saved, None, None).unwrap();
        assert!(!listed(&server));
        assert!(server.dispatch_tool(eva_images::NAME, args).unwrap().is_error);
        assert!(!dir.join("image-usage").exists());
    }

    #[test]
    fn stdio_initialize_and_tools_list_roundtrip() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "eva-mcp-cmd-unit-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let server = EvaMcpServer::new(dir.clone(), dir.clone(), &[], false);
        let reqs = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"eva_skills_list","arguments":{"kit":"freehand"}}}"#,
            "\n"
        );

        let mut out = Vec::new();
        serve_stdio(&server, Cursor::new(reqs.as_bytes()), &mut out).expect("serve_stdio");
        let text = String::from_utf8(out).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "expected 3 responses, got:\n{text}");

        let init: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "eva");

        let list: Value = serde_json::from_str(lines[1]).unwrap();
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        let expected_tools = [
            "eva_web_read",
            "eva_web_search",
            "eva_skills_list",
            "eva_skills_read",
            "eva_plugins_list",
            "eva_plugin_load",
            "eva_plugin_call",
        ];
        for expected in expected_tools {
            assert!(
                names.contains(&expected),
                "missing tool '{expected}' in {names:?}"
            );
        }
        assert!(names.contains(&eva_mcp::visuals::NAME));

        let skills_resp: Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(skills_resp["result"]["isError"], false);
        let skills_arr = skills_resp["result"]["structuredContent"]["skills"]
            .as_array()
            .unwrap();
        assert!(skills_arr.is_empty(), "{skills_arr:?}");

        // Read-only mode hides mutating tools and refuses direct calls.
        let ro_server = EvaMcpServer::new(dir.clone(), dir.clone(), &[], true);
        let ro_tools = eva_mcp::block_on(ro_server.list_tools()).unwrap();
        let ro_names: Vec<&str> = ro_tools.iter().map(|t| t.name.as_str()).collect();
        assert!(!ro_names.contains(&"eva_runs_start"));
        assert!(!ro_names.contains(&"eva_memory_remember"));
        assert!(ro_names.contains(&"eva_plugin_call"));


        let _ = std::fs::remove_dir_all(&dir);
    }
}
