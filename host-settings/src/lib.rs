//! ⭐ **The native peer's settings, as both sides speak them** (`B-376`): the call
//! `app/host-settings` `set` and the record B keeps of its settings. The handler is
//! `entity-browser-backend`'s `host_settings`; the screen is the app's. Read that module's doc for
//! what each setting does and why a setting is a call and not a write.
//!
//! ⚠ **PROVISIONAL names**, like `app/folder-sync`: nothing in arch's conventions names this call or
//! its record; they are our host's, in our app's namespace (`-13-j` §4 reports it).

pub mod access;

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;

/// Where the handler is bound: `/{B}/app/host-settings`. ⚠ A prototype name.
pub const PATTERN: &str = "app/host-settings";
/// The operation.
pub const SET: &str = "set";
/// The request: `{setting, value}`.
pub const SET_TYPE: &str = "app/host-settings/set";
/// The answer: `{setting, outcome}` — `applied` or `restarting`.
pub const ANSWER_TYPE: &str = "app/host-settings/answer";
/// The record's type.
pub const RECORD_TYPE: &str = "app/host-settings/record";

/// `/{peer}/app/entity-browser/host/settings` — the one record, and the resource a `set` is checked
/// on. The namespace is the app's (`CONVENTION_NS` spells the same segment), because these are this
/// host's settings and no extension's.
pub fn record_path(peer_id: &str) -> String {
    format!("/{peer_id}/app/{}/host/settings", entity_sdk_convention::app_paths::CONVENTION_NS)
}

/// `entity://{peer}/app/host-settings`.
pub fn handler_uri(peer_id: &str) -> String {
    format!("entity://{peer_id}/{PATTERN}")
}

/// One setting, with the value asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    /// Serve `system/signaling` (a rendezvous). On restart.
    SignalingNode(bool),
    /// Ask the router to forward the listener's port. On restart.
    PortMapping(bool),
    /// Serve the app over HTTP to this network. Live.
    AppServer(bool),
    /// The native peer's log level (`off`/`error`/`warn`/`info`/`debug`/`trace`). Live; not kept
    /// across a restart of the process (it never was).
    LogLevel(String),
    /// Serve `host/process` and grant the manager a shell on this host (`B-375`). On restart.
    Terminal(bool),
    /// ⭐ **What this peer calls itself** (`B-441`; arch's FEED F-6 draft): B writes it as the `title`
    /// of its own alias for itself, `/{B}/system/peer/self/alias`, which every peer that connects may read. Live.
    /// Asked by a call, never written into B's tree by the caller (the manager writes nothing in B's
    /// own namespace, `manager_grant` §7b).
    Name(String),
}

impl Setting {
    /// The name on the wire and in the record.
    pub fn name(&self) -> &'static str {
        match self {
            Setting::SignalingNode(_) => "signaling_node",
            Setting::PortMapping(_) => "port_mapping",
            Setting::AppServer(_) => "app_server",
            Setting::LogLevel(_) => "log_level",
            Setting::Terminal(_) => "terminal",
            Setting::Name(_) => "name",
        }
    }

    fn value(&self) -> Value {
        match self {
            Setting::SignalingNode(b) | Setting::PortMapping(b) | Setting::AppServer(b) | Setting::Terminal(b) => {
                Value::Bool(*b)
            }
            Setting::LogLevel(l) | Setting::Name(l) => text(l.clone()),
        }
    }
}

/// `set` params, for a caller.
pub fn set_params(setting: &Setting) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![
        (text("setting"), text(setting.name())),
        (text("value"), setting.value()),
    ]));
    Entity::new(SET_TYPE, data).map_err(|e| format!("host-settings params: {e}"))
}

/// `set` params, for the handler.
pub fn decode_params(params: &Entity) -> Result<Setting, String> {
    if params.entity_type != SET_TYPE {
        return Err(format!("expected {SET_TYPE}, got {}", params.entity_type));
    }
    let value: Value = ciborium::from_reader(params.data.as_slice()).map_err(|e| format!("cbor: {e}"))?;
    let field = |key: &str| {
        value
            .as_map()
            .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)))
            .map(|(_, v)| v.clone())
    };
    let name = field("setting").and_then(|v| v.as_text().map(str::to_string)).ok_or("no `setting`")?;
    let v = field("value").ok_or("no `value`")?;
    let flag = || v.as_bool().ok_or_else(|| format!("`{name}` takes true or false"));
    Ok(match name.as_str() {
        "signaling_node" => Setting::SignalingNode(flag()?),
        "port_mapping" => Setting::PortMapping(flag()?),
        "app_server" => Setting::AppServer(flag()?),
        "log_level" => Setting::LogLevel(v.as_text().ok_or("`log_level` takes a level name")?.to_string()),
        "terminal" => Setting::Terminal(flag()?),
        "name" => Setting::Name(v.as_text().ok_or("`name` takes a name")?.to_string()),
        other => return Err(format!("no setting called `{other}`")),
    })
}

/// What B says about its settings: each one as configured, and what is running because of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostSettingsRecord {
    /// Configured: serve a rendezvous.
    pub signaling_node: bool,
    /// Running: this peer serves `system/signaling` now.
    pub signaling_serving: bool,
    /// Running: the address another device on this network dials (the listener's, made
    /// connectable: never the wildcard).
    pub ws_addr: Option<String>,
    /// Configured: ask the router for a door.
    pub port_mapping: bool,
    /// Running: a lease is asking the router now.
    pub port_mapping_asked: bool,
    /// Running: the address the router forwards from the internet, only while one works.
    pub external_addr: Option<String>,
    /// Why there is no such address, when there is a reason worth showing. Absent while still
    /// asking: *asking* and *refused* are different things to do next.
    pub port_mapping_note: Option<String>,
    /// Configured: serve the app over HTTP.
    pub app_server: bool,
    /// Running: the URL another device types, when serving.
    pub app_server_url: Option<String>,
    /// Why the app server is not serving, when it was asked to and could not.
    pub app_server_error: Option<String>,
    /// The rendezvous a visitor to the app server is provisioned with, when there is one.
    pub app_server_node: Option<String>,
    /// The log level now.
    pub log_level: String,
    /// Configured: let the manager open a shell here.
    pub terminal: bool,
    /// Running: `host/process` is served and the manager's grant names [`Self::terminal_program`].
    pub terminal_serving: bool,
    /// The one program the grant names, by absolute path: this host's shell. What a terminal pane
    /// starts, since `host/process` starts only a program its grant names literally (§4.1).
    pub terminal_program: Option<String>,
    /// **This host cannot serve a terminal at all** (Windows: no pseudo-terminal, PROCESS 15.6
    /// `os_refused`). A screen offers no switch for it. Absent on the wire from an older B, which
    /// reads as `false`: every B before this field could serve one.
    pub terminal_unavailable: bool,
    /// What this peer calls itself (its feed profile's `title`, `B-441`). Absent: it names itself
    /// nothing, or the record is an older B's.
    pub name: Option<String>,
}

impl HostSettingsRecord {
    /// **Is `setting` in effect, by this record** — configured AND running, where the record says
    /// both. The test a screen waits on after asking: a configured value alone is what was asked,
    /// and only the running half says B did it.
    pub fn shows(&self, setting: &Setting) -> bool {
        match setting {
            Setting::SignalingNode(on) => self.signaling_node == *on && self.signaling_serving == *on,
            Setting::PortMapping(on) => self.port_mapping == *on && self.port_mapping_asked == *on,
            // An app server asked for and unable to bind is applied, and failed: its error says so.
            Setting::AppServer(on) => self.app_server == *on && (*on || self.app_server_url.is_none()),
            Setting::LogLevel(level) => self.log_level == *level,
            Setting::Terminal(on) => self.terminal == *on && self.terminal_serving == *on,
            Setting::Name(n) => self.name.as_deref() == Some(n.trim()),
        }
    }

    pub fn to_entity(&self) -> Result<Entity, String> {
        let opt = |o: &Option<String>| o.clone().map(text).unwrap_or(Value::Null);
        let data = to_ecf(&Value::Map(vec![
            (text("signaling_node"), Value::Bool(self.signaling_node)),
            (text("signaling_serving"), Value::Bool(self.signaling_serving)),
            (text("ws_addr"), opt(&self.ws_addr)),
            (text("port_mapping"), Value::Bool(self.port_mapping)),
            (text("port_mapping_asked"), Value::Bool(self.port_mapping_asked)),
            (text("external_addr"), opt(&self.external_addr)),
            (text("port_mapping_note"), opt(&self.port_mapping_note)),
            (text("app_server"), Value::Bool(self.app_server)),
            (text("app_server_url"), opt(&self.app_server_url)),
            (text("app_server_error"), opt(&self.app_server_error)),
            (text("app_server_node"), opt(&self.app_server_node)),
            (text("log_level"), text(self.log_level.clone())),
            (text("terminal"), Value::Bool(self.terminal)),
            (text("terminal_serving"), Value::Bool(self.terminal_serving)),
            (text("terminal_program"), opt(&self.terminal_program)),
            (text("terminal_unavailable"), Value::Bool(self.terminal_unavailable)),
            (text("name"), opt(&self.name)),
        ]));
        Entity::new(RECORD_TYPE, data).map_err(|e| format!("host-settings record: {e}"))
    }

    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        if entity.entity_type != RECORD_TYPE {
            return Err(format!("expected {RECORD_TYPE}, got {}", entity.entity_type));
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))?;
        let map = value.as_map().ok_or("record is not a map")?;
        let get = |key: &str| map.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v);
        let flag = |key: &str| get(key).and_then(Value::as_bool).unwrap_or(false);
        let opt = |key: &str| get(key).and_then(Value::as_text).map(str::to_string);
        Ok(Self {
            signaling_node: flag("signaling_node"),
            signaling_serving: flag("signaling_serving"),
            ws_addr: opt("ws_addr"),
            port_mapping: flag("port_mapping"),
            port_mapping_asked: flag("port_mapping_asked"),
            external_addr: opt("external_addr"),
            port_mapping_note: opt("port_mapping_note"),
            app_server: flag("app_server"),
            app_server_url: opt("app_server_url"),
            app_server_error: opt("app_server_error"),
            app_server_node: opt("app_server_node"),
            log_level: opt("log_level").unwrap_or_default(),
            terminal: flag("terminal"),
            terminal_serving: flag("terminal_serving"),
            terminal_program: opt("terminal_program"),
            terminal_unavailable: flag("terminal_unavailable"),
            name: opt("name"),
        })
    }
}


/// What a `set` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Applied; the record already says so.
    Applied,
    /// The peer restarts to apply it; the record says so when it is back.
    Restarting,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Applied => "applied",
            Outcome::Restarting => "restarting",
        }
    }

    fn from_answer(answer: &Entity) -> Option<Self> {
        let value: Value = ciborium::from_reader(answer.data.as_slice()).ok()?;
        let outcome = value
            .as_map()?
            .iter()
            .find(|(k, _)| k.as_text() == Some("outcome"))
            .and_then(|(_, v)| v.as_text())?;
        match outcome {
            "applied" => Some(Outcome::Applied),
            "restarting" => Some(Outcome::Restarting),
            _ => None,
        }
    }
}

/// What reading a peer's settings found.
#[derive(Debug, Clone, PartialEq, Eq)]
// One read's answer, handed back and matched at once, never held in bulk: boxing the record would
// buy nothing and churn every caller (it crossed clippy's threshold with `name`, `B-441`).
#[allow(clippy::large_enum_variant)]
pub enum Read {
    /// The record.
    Record(HostSettingsRecord),
    /// The peer keeps no such record: it is not a native peer of ours, or it predates the call.
    None,
    /// The peer refused the read (401/403): this caller holds no grant on it.
    Refused,
}

fn on_record(host: &str) -> entity_handler::ExecuteOptions {
    entity_handler::ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![record_path(host)], exclude: vec![] }),
        ..Default::default()
    }
}

fn refusal_text(result: &entity_handler::HandlerResult) -> String {
    let value: Option<Value> = ciborium::from_reader(result.result.data.as_slice()).ok();
    let message = value.as_ref().and_then(|v| v.as_map()).and_then(|m| {
        m.iter().find(|(k, _)| k.as_text() == Some("message")).and_then(|(_, v)| v.as_text())
    });
    match message {
        Some(m) => format!("{} ({m})", result.status),
        None => result.status.to_string(),
    }
}

/// ⭐ **Read `host`'s settings record** over the caller's connection, by the caller's grant.
pub async fn read(dispatch: &entity_sdk_dispatch::dispatch_handle::DispatchHandle, host: &str) -> Result<Read, String> {
    let empty = Entity::new("system/empty", to_ecf(&Value::Null)).map_err(|e| e.to_string())?;
    let result = entity_sdk_dispatch::remote_read::remote_execute(
        dispatch,
        format!("entity://{host}/system/tree"),
        "get".into(),
        empty,
        on_record(host),
    )
    .await
    .map_err(|e| e.to_string())?;
    match result.status {
        200 => HostSettingsRecord::from_entity(&result.result).map(Read::Record),
        404 => Ok(Read::None),
        401 | 403 => Ok(Read::Refused),
        _ => Err(format!("reading the settings answered {}", refusal_text(&result))),
    }
}

/// ⭐ **Ask `host` to change one setting** over the caller's connection, by the caller's grant.
/// The guards are the peer's (the kernel checks the grant; the body checks the setting): a refusal
/// comes back as `Err` with the peer's own sentence.
pub async fn set(
    dispatch: &entity_sdk_dispatch::dispatch_handle::DispatchHandle,
    host: &str,
    setting: &Setting,
) -> Result<Outcome, String> {
    let result = entity_sdk_dispatch::remote_read::remote_execute(
        dispatch,
        handler_uri(host),
        SET.into(),
        set_params(setting)?,
        on_record(host),
    )
    .await
    .map_err(|e| e.to_string())?;
    if result.status != 200 {
        return Err(refusal_text(&result));
    }
    Outcome::from_answer(&result.result).ok_or_else(|| "the peer's answer named no outcome".to_string())
}

/// What [`set_and_confirm`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    /// The last record read, if any read succeeded: what the screen shows next.
    pub record: Option<HostSettingsRecord>,
    /// The record shows the setting in effect.
    pub applied: bool,
}

/// ⭐ [`set_and_confirm`], and when the setting is [`Setting::Name`] and took effect, **read the name back from
/// `host` and keep its profile at the same path on `keep`** (`B-441`; the page's kept copy,
/// `/{host}/system/peer/self/alias`), so a label that shows what `host` calls itself says the new name at once
/// rather than at the kept duty's next pass. A read that fails keeps what was held: the duty reads it later.
pub async fn set_and_confirm_keeping<P: std::future::Future<Output = ()>>(
    dispatch: &entity_sdk_dispatch::dispatch_handle::DispatchHandle,
    keep: Option<entity_sdk_dispatch::dispatch_handle::DispatchHandle>,
    host: &str,
    setting: &Setting,
    tries: u32,
    pause: impl FnMut() -> P,
) -> Result<Confirmation, String> {
    let done = set_and_confirm(dispatch, host, setting, tries, pause).await?;
    if let (Some(keep), Setting::Name(_), true) = (keep, setting, done.applied) {
        if let Ok(Some(read)) = entity_sdk_feed::profile::read_profile(&dispatch.open_only(), host).await {
            let at = entity_sdk_feed::profile::profile_path(host);
            entity_sdk_port::write::rewrite_awaited(keep, at, move |held| {
                (held.map(|e| e.content_hash) != Some(read.content_hash)).then(|| read.clone())
            })
            .await;
        }
    }
    Ok(done)
}

/// ⭐ **Ask `host` for one setting, then read its record until it shows the setting in effect**,
/// or `tries` reads have not. A restarting setting drops the caller's connection for seconds, so a
/// screen that showed only the answer showed nothing happening (operator's desktop, 12-13: *"I
/// turned it off and it did nothing"*, while B had). `pause` is the caller's timer, called between
/// reads: this package has none of its own and runs on both sides.
async fn set_and_confirm<P: std::future::Future<Output = ()>>(
    dispatch: &entity_sdk_dispatch::dispatch_handle::DispatchHandle,
    host: &str,
    setting: &Setting,
    tries: u32,
    mut pause: impl FnMut() -> P,
) -> Result<Confirmation, String> {
    set(dispatch, host, setting).await?;
    let mut record = None;
    for _ in 0..tries {
        // A read while B restarts fails: the link is down. That is the wait, not an answer.
        if let Ok(Read::Record(r)) = read(dispatch, host).await {
            let applied = r.shows(setting);
            record = Some(r);
            if applied {
                return Ok(Confirmation { record, applied: true });
            }
        }
        pause().await;
    }
    Ok(Confirmation { record, applied: false })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_round_trips_and_a_wrong_one_is_refused() {
        for s in [
            Setting::SignalingNode(true),
            Setting::PortMapping(false),
            Setting::AppServer(true),
            Setting::LogLevel("debug".into()),
            Setting::Terminal(true),
            Setting::Name("home desktop".into()),
        ] {
            assert_eq!(decode_params(&set_params(&s).unwrap()).unwrap(), s);
        }
        let named = |name: &str, v: Value| {
            Entity::new(SET_TYPE, to_ecf(&Value::Map(vec![(text("setting"), text(name)), (text("value"), v)]))).unwrap()
        };
        assert!(decode_params(&named("enabled", Value::Bool(false))).is_err(), "run-this-peer is not a host setting");
        assert!(decode_params(&named("app_server", text("yes"))).is_err());
        assert!(decode_params(&named("log_level", Value::Bool(true))).is_err());
        assert!(decode_params(&named("name", Value::Bool(true))).is_err());
    }

    /// `B-441`: a name is in effect when B's record says it — B's own profile, trimmed.
    #[test]
    fn a_name_shows_when_the_record_says_it() {
        let r = HostSettingsRecord { name: Some("home desktop".into()), ..Default::default() };
        assert!(r.shows(&Setting::Name(" home desktop ".into())));
        assert!(!r.shows(&Setting::Name("laptop".into())));
        assert!(!HostSettingsRecord::default().shows(&Setting::Name("home desktop".into())), "an older B says no name");
    }

    /// A setting is in effect only when the running half agrees with the configured half: a record
    /// that says *asked* and not *serving* is still being applied.
    #[test]
    fn a_setting_shows_in_effect_only_when_what_runs_agrees() {
        let mut r = HostSettingsRecord { signaling_node: false, signaling_serving: true, ..Default::default() };
        assert!(!r.shows(&Setting::SignalingNode(false)), "configured off and still serving is not off");
        r.signaling_serving = false;
        assert!(r.shows(&Setting::SignalingNode(false)));
        assert!(!r.shows(&Setting::SignalingNode(true)));
        let failed = HostSettingsRecord { app_server: true, app_server_error: Some("port held".into()), ..Default::default() };
        assert!(failed.shows(&Setting::AppServer(true)), "asked for and failed is applied; its error says why");
        let lingering = HostSettingsRecord { app_server: false, app_server_url: Some("http://x".into()), ..Default::default() };
        assert!(!lingering.shows(&Setting::AppServer(false)), "configured off and still serving is not off");
        let asked = HostSettingsRecord { terminal: true, terminal_serving: false, ..Default::default() };
        assert!(!asked.shows(&Setting::Terminal(true)), "asked for and not yet served is not on");
    }

    #[test]
    fn the_record_round_trips() {
        let r = HostSettingsRecord {
            signaling_node: true,
            signaling_serving: true,
            ws_addr: Some("ws://192.168.1.2:4041".into()),
            port_mapping: true,
            port_mapping_asked: true,
            external_addr: None,
            port_mapping_note: Some("the router answered no".into()),
            app_server: true,
            app_server_url: Some("http://192.168.1.2:8081".into()),
            app_server_error: None,
            app_server_node: Some("12D3KooWnode".into()),
            log_level: "info".into(),
            terminal: true,
            terminal_serving: true,
            terminal_program: Some("/bin/bash".into()),
            terminal_unavailable: true,
            name: Some("home desktop".into()),
        };
        assert_eq!(HostSettingsRecord::from_entity(&r.to_entity().unwrap()).unwrap(), r);
    }

    /// A record from a B that predates `terminal_unavailable` reads as a host that CAN serve one:
    /// every B before the field could, and hiding its switch would take a working terminal away.
    #[test]
    fn an_older_record_without_the_field_reads_as_available() {
        let data = to_ecf(&Value::Map(vec![(text("terminal"), Value::Bool(false)), (text("log_level"), text("info"))]));
        let old = Entity::new(RECORD_TYPE, data).unwrap();
        assert!(!HostSettingsRecord::from_entity(&old).unwrap().terminal_unavailable);
    }
}
