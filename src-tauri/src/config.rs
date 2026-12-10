use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub github_token: Option<String>,
    pub claude_bin: String,
    pub poll_interval_secs: u64,
    pub comment_signature: String,
    pub theme: String,
    /// How "Open in terminal" starts claude: a command with `{dir}`,
    /// `{command}` and `{title}`, or empty for the system terminal.
    pub terminal: String,
    /// What the Dependabot page asks Claude to run on a repo's update queue.
    pub dependabot_command: String,
    pub telegram: TelegramConfig,
    /// iCal feeds the dashboard's Today card reads, besides Google Calendar.
    pub calendars: Vec<CalendarFeed>,
    /// The one feed older versions had; `load` moves it into `calendars`.
    #[serde(skip_serializing)]
    pub calendar_url: String,
    /// Local time, `HH:MM`, until which the Today card counts free time.
    pub workday_end: String,
    /// OAuth client (type "Desktop app") for reading Google Calendar.
    pub google_client_id: String,
    pub google_client_secret: String,
    /// Calendars the Today card reads; empty = your primary calendar.
    pub google_calendars: Vec<String>,
    /// Local picture for sector headers without their own; empty = the built-in one.
    pub header_image: String,
    pub targets: Vec<Target>,
    pub inputs: Vec<Input>,
    pub schedules: Vec<Schedule>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CalendarFeed {
    /// Shown on its events; empty = the name the feed gives itself.
    pub name: String,
    /// The calendar's secret iCal address.
    pub url: String,
}

/// A Claude run that starts on its own at set times.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub target_id: String,
    pub repo: String,
    pub prompt: String,
    pub every: Every,
    /// Local time of day, `HH:MM`, for daily and weekly schedules.
    pub time: String,
    /// Weekdays for weekly schedules, 0 = Monday.
    pub days: Vec<u8>,
    pub every_hours: u32,
    /// None runs read-only (`plan`); a mode such as `acceptEdits` lets the
    /// run change code.
    pub permission_mode: Option<String>,
    /// Attach the sector's dashboard data: PRs, reviews, errors, inbox.
    pub include_overview: bool,
    pub telegram: bool,
    pub notify: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Every {
    Day,
    Week,
    Hours,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            target_id: String::new(),
            repo: String::new(),
            prompt: String::new(),
            every: Every::Day,
            time: "08:00".into(),
            days: vec![0],
            every_hours: 24,
            permission_mode: None,
            include_overview: true,
            telegram: true,
            notify: true,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            github_token: None,
            claude_bin: "claude".into(),
            poll_interval_secs: 60,
            comment_signature: "🤖".into(),
            theme: "holo".into(),
            terminal: String::new(),
            dependabot_command: "/deps".into(),
            telegram: TelegramConfig::default(),
            calendars: Vec::new(),
            calendar_url: String::new(),
            workday_end: "18:00".into(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            google_calendars: Vec::new(),
            header_image: String::new(),
            targets: Vec::new(),
            inputs: Vec::new(),
            schedules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Input {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub notify: bool,
    pub forward_telegram: bool,
    /// Also notify when an item comes back because its revision changed,
    /// e.g. an error incident occurring again.
    pub notify_again: bool,
    /// Sector whose repos are offered when starting a Claude run from an item.
    pub target_id: Option<String>,
    pub source: InputSource,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            label: String::new(),
            enabled: true,
            notify: true,
            forward_telegram: false,
            notify_again: false,
            target_id: None,
            source: InputSource::Feed(Box::default()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InputSource {
    Slack(SlackConfig),
    Discord(DiscordConfig),
    Feed(Box<FeedConfig>),
}

impl InputSource {
    pub fn kind(&self) -> &'static str {
        match self {
            InputSource::Slack(_) => "slack",
            InputSource::Discord(_) => "discord",
            InputSource::Feed(_) => "feed",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SlackConfig {
    /// User token (xoxp-…): search.messages only works with one.
    pub token: String,
    /// Channel ids (C…) or names (#general).
    pub channels: Vec<String>,
    pub mentions: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscordConfig {
    pub bot_token: String,
    /// Your Discord user id, for mention matching.
    pub user_id: String,
    pub channel_ids: Vec<String>,
    pub mentions: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// Any JSON endpoint that lists items, mapped onto inbox fields by dotted paths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeedConfig {
    pub url: String,
    /// Substituted for `{token}` in the URL, header values and body, so the
    /// secret has one masked field however the API wants it sent.
    pub token: String,
    /// Named values filled in as `{name}` wherever the token is, and in the
    /// link template, so an id an API needs is a field rather than an edit to
    /// the request body.
    pub params: Vec<Header>,
    /// GET or POST; POST sends `body` as JSON, which covers GraphQL APIs.
    pub method: String,
    pub body: String,
    pub headers: Vec<Header>,
    /// Path to the item array, e.g. `items` or `data.results`; empty = the response itself.
    pub items_path: String,
    pub id_field: String,
    pub title_field: String,
    pub body_field: String,
    pub author_field: String,
    pub created_field: String,
    pub url_field: String,
    /// Used when `url_field` is empty, e.g. `https://example.com/feedback/{id}`.
    pub url_template: String,
    /// When this value changes, a stored item comes back as unread, even if done.
    pub revision_field: String,
    /// Field that says the item is finished at the source, e.g. `state`.
    pub done_field: String,
    /// Comma-separated values of `done_field` that mean done; empty means any
    /// non-empty value, e.g. a `resolvedAt` timestamp.
    pub done_values: String,
    /// One item's full record, e.g. `https://…/feedback/{id}`, fetched with
    /// the same token when a Claude run starts from the item, so its
    /// discussion goes into the run's context.
    pub detail_url: String,
    pub interval_secs: u64,
}

impl Default for FeedConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            token: String::new(),
            params: Vec::new(),
            method: "GET".into(),
            body: String::new(),
            headers: Vec::new(),
            items_path: "items".into(),
            id_field: "id".into(),
            title_field: "title".into(),
            body_field: "body".into(),
            author_field: "author".into(),
            created_field: "createdAt".into(),
            url_field: "url".into(),
            url_template: String::new(),
            revision_field: String::new(),
            done_field: String::new(),
            done_values: String::new(),
            detail_url: String::new(),
            interval_secs: 120,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TelegramConfig {
    pub enabled: bool,
    pub bot_token: String,
    pub allowed_chat_ids: Vec<i64>,
    /// Minutes without keyboard or mouse input after which notifications go to
    /// Telegram; before that you are at the computer and get desktop ones.
    pub idle_minutes: u32,
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            allowed_chat_ids: Vec::new(),
            idle_minutes: 5,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(from = "CheckoutRepr", rename_all = "camelCase")]
pub struct Checkout {
    pub path: String,
    /// Where run worktrees go; relative to the checkout or absolute. Empty = detect.
    pub worktree_dir: String,
    /// Run in each new worktree, e.g. `bin/setup`.
    pub setup: String,
    /// Run in a worktree before it is removed, e.g. `bin/teardown`.
    pub teardown: String,
}

/// Older configs stored a checkout as a bare path string.
#[derive(Deserialize)]
#[serde(untagged)]
enum CheckoutRepr {
    Path(String),
    #[serde(rename_all = "camelCase")]
    Full {
        path: String,
        #[serde(default)]
        worktree_dir: String,
        #[serde(default)]
        setup: String,
        #[serde(default)]
        teardown: String,
    },
}

impl From<CheckoutRepr> for Checkout {
    fn from(r: CheckoutRepr) -> Self {
        match r {
            CheckoutRepr::Path(path) => Checkout {
                path,
                ..Default::default()
            },
            CheckoutRepr::Full {
                path,
                worktree_dir,
                setup,
                teardown,
            } => Checkout {
                path,
                worktree_dir,
                setup,
                teardown,
            },
        }
    }
}

impl Checkout {
    pub fn path_buf(&self) -> PathBuf {
        expand_home(self.path.trim())
    }
}

/// A sector header image value meaning "the built-in scene", even when a
/// global picture is set.
pub const BUILTIN_HEADER: &str = "builtin";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    /// `owner` for a whole org/user, `owner/repo` for a single repository.
    pub scope: String,
    pub label: String,
    pub claude_config_dir: Option<String>,
    /// `owner/repo` → local checkout used as the base for run worktrees.
    pub repo_paths: HashMap<String, Checkout>,
    pub trigger: String,
    /// GitHub logins allowed to trigger runs via comments. Empty = only the viewer.
    pub allowed_users: Vec<String>,
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    pub model: Option<String>,
    pub watch_comments: bool,
    pub notify_new_items: bool,
    /// Custom open-issue sections; when non-empty they replace "Unassigned issues".
    pub views: Vec<IssueView>,
    /// For an org sector: only these `owner/repo`s. Empty = every repo.
    pub repos: Vec<String>,
    /// An AppSignal feed input whose credentials show this sector's errors
    /// for the current deploy on its dashboard.
    pub appsignal_input_id: Option<String>,
    pub appsignal_scope: ErrorScope,
    /// Inputs whose open items get a card on this sector's dashboard.
    pub inbox_input_ids: Vec<String>,
    /// Local picture for this sector's dashboard header; empty = the global
    /// one, [`BUILTIN_HEADER`] = the built-in scene.
    pub header_image: String,
}

/// Which AppSignal errors a sector's dashboard shows. `Deploy` needs the app
/// to report deploys; without any it falls back to open errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrorScope {
    #[default]
    Deploy,
    Open,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueView {
    pub id: String,
    pub title: String,
    pub issue_types: Vec<String>,
    /// ProjectV2 number under the scope's owner.
    pub project: Option<u32>,
    /// Project "Status" values to keep; empty = any status on that project.
    pub statuses: Vec<String>,
    /// "any", "me" or "none".
    pub assignee: String,
    /// Raw search qualifiers appended to the query, e.g. `label:backend`.
    pub extra: String,
}

impl Default for IssueView {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: String::new(),
            issue_types: Vec::new(),
            project: None,
            statuses: Vec::new(),
            assignee: "any".into(),
            extra: String::new(),
        }
    }
}

impl IssueView {
    pub fn search_query(&self, target: &Target) -> String {
        let mut q = vec![
            "is:open".to_string(),
            "is:issue".into(),
            target.search_qualifier(),
            "archived:false".into(),
        ];
        let types: Vec<String> = self
            .issue_types
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .map(|t| {
                if t.contains(' ') {
                    format!("\"{t}\"")
                } else {
                    t.to_string()
                }
            })
            .collect();
        if !types.is_empty() {
            q.push(format!("type:{}", types.join(",")));
        }
        if let Some(n) = self.project {
            q.push(format!("project:{}/{n}", target.owner()));
        }
        match self.assignee.as_str() {
            "me" => q.push("assignee:@me".into()),
            "none" => q.push("no:assignee".into()),
            _ => {}
        }
        if !self.extra.trim().is_empty() {
            q.push(self.extra.trim().to_string());
        }
        q.push("sort:updated-desc".into());
        q.join(" ")
    }
}

impl Default for Target {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            scope: String::new(),
            label: String::new(),
            claude_config_dir: None,
            repo_paths: HashMap::new(),
            trigger: "/claude".into(),
            allowed_users: Vec::new(),
            permission_mode: "acceptEdits".into(),
            allowed_tools: Vec::new(),
            model: None,
            watch_comments: true,
            notify_new_items: true,
            views: Vec::new(),
            repos: Vec::new(),
            appsignal_input_id: None,
            appsignal_scope: ErrorScope::Deploy,
            inbox_input_ids: Vec::new(),
            header_image: String::new(),
        }
    }
}

impl Target {
    pub fn is_repo(&self) -> bool {
        self.scope.contains('/')
    }

    pub fn owner(&self) -> &str {
        self.scope.split('/').next().unwrap_or(&self.scope)
    }

    pub fn selected_repos(&self) -> Vec<&str> {
        if self.is_repo() {
            return Vec::new();
        }
        self.repos
            .iter()
            .map(|r| r.trim())
            .filter(|r| r.contains('/'))
            .collect()
    }

    /// GitHub search caps a query at 256 characters, and the other qualifiers
    /// need room; a longer repo selection searches the org and filters the
    /// results with `covers` instead.
    pub fn search_qualifier(&self) -> String {
        const REPO_LIST_BUDGET: usize = 120;
        if self.is_repo() {
            return format!("repo:{}", self.scope);
        }
        let selected = self.selected_repos();
        let list = selected
            .iter()
            .map(|r| format!("repo:{r}"))
            .collect::<Vec<_>>()
            .join(" ");
        if !selected.is_empty() && list.len() <= REPO_LIST_BUDGET {
            list
        } else {
            format!("org:{}", self.scope)
        }
    }

    pub fn covers(&self, repo: &str) -> bool {
        if self.is_repo() {
            return self.scope.eq_ignore_ascii_case(repo);
        }
        let in_org = repo
            .split('/')
            .next()
            .is_some_and(|owner| owner.eq_ignore_ascii_case(&self.scope));
        let selected = self.selected_repos();
        in_org && (selected.is_empty() || selected.iter().any(|r| r.eq_ignore_ascii_case(repo)))
    }

    pub fn checkout(&self, repo: &str) -> Option<Checkout> {
        self.repo_paths
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(repo))
            .map(|(_, v)| v.clone())
            .filter(|c| !c.path.trim().is_empty())
    }

    pub fn claude_dir(&self) -> Option<PathBuf> {
        self.claude_config_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(expand_home)
    }

    pub fn may_trigger(&self, login: &str, viewer: &str) -> bool {
        if self.allowed_users.is_empty() {
            login.eq_ignore_ascii_case(viewer)
        } else {
            self.allowed_users
                .iter()
                .any(|u| u.eq_ignore_ascii_case(login))
        }
    }
}

pub fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(p)
}

pub fn load(path: &Path) -> Config {
    let mut cfg: Config = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    fill_preset_mappings(&mut cfg);
    move_calendar_url(&mut cfg);
    cfg
}

fn move_calendar_url(cfg: &mut Config) {
    let url = std::mem::take(&mut cfg.calendar_url);
    if !url.trim().is_empty() && !cfg.calendars.iter().any(|c| c.url == url) {
        cfg.calendars.push(CalendarFeed {
            name: String::new(),
            url,
        });
    }
}

/// Feedback inputs saved before feeds had these mappings get the ones their
/// preset now has.
fn fill_preset_mappings(cfg: &mut Config) {
    for input in &mut cfg.inputs {
        let InputSource::Feed(f) = &mut input.source else {
            continue;
        };
        if !f.url.contains("fleetyards.net/api/v1/feedback") {
            continue;
        }
        if f.done_field.trim().is_empty() {
            f.done_field = "state".into();
            f.done_values = "resolved".into();
        }
        if f.detail_url.trim().is_empty() {
            f.detail_url = format!("{}/{{id}}", f.url.trim().trim_end_matches('/'));
        }
    }
}

pub fn save(path: &Path, config: &Config) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(config)?)?;
    std::fs::rename(tmp, path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_single_calendar_address_becomes_a_feed() {
        let mut cfg: Config =
            serde_json::from_str(r#"{"calendarUrl":"https://example.com/a.ics"}"#).unwrap();
        move_calendar_url(&mut cfg);
        assert_eq!(cfg.calendars[0].url, "https://example.com/a.ics");
        let saved = serde_json::to_string(&cfg).unwrap();
        assert!(!saved.contains("calendarUrl"));
        let mut again: Config = serde_json::from_str(&saved).unwrap();
        move_calendar_url(&mut again);
        assert_eq!(again.calendars.len(), 1);
    }

    #[test]
    fn feedback_inputs_get_their_preset_mappings() {
        let mut cfg = Config::default();
        cfg.inputs.push(Input {
            source: InputSource::Feed(Box::new(FeedConfig {
                url: "https://admin.fleetyards.net/api/v1/feedback/".into(),
                ..FeedConfig::default()
            })),
            ..Input::default()
        });
        fill_preset_mappings(&mut cfg);
        let InputSource::Feed(f) = &cfg.inputs[0].source else {
            panic!("not a feed");
        };
        assert_eq!(
            (f.done_field.as_str(), f.done_values.as_str()),
            ("state", "resolved")
        );
        assert_eq!(
            f.detail_url,
            "https://admin.fleetyards.net/api/v1/feedback/{id}"
        );
    }

    fn org(repos: &[&str]) -> Target {
        Target {
            scope: "acme".into(),
            repos: repos.iter().map(|r| r.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn org_without_selection_covers_every_repo() {
        let t = org(&[]);
        assert_eq!(t.search_qualifier(), "org:acme");
        assert!(t.covers("acme/anything"));
        assert!(!t.covers("other/anything"));
    }

    #[test]
    fn selected_repos_narrow_search_and_coverage() {
        let t = org(&["acme/web", "acme/api"]);
        assert_eq!(t.search_qualifier(), "repo:acme/web repo:acme/api");
        assert!(t.covers("ACME/web"));
        assert!(!t.covers("acme/docs"));
    }

    #[test]
    fn long_selection_falls_back_to_org_search() {
        let many: Vec<String> = (0..12)
            .map(|i| format!("acme/repository-number-{i}"))
            .collect();
        let t = org(&many.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(t.search_qualifier(), "org:acme");
        assert!(t.covers("acme/repository-number-3"));
        assert!(!t.covers("acme/web"));
    }
}
