use crate::config::{self, Config, Target};
use crate::db::Db;
use crate::github::{self, Gh};
use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::{Mutex, Notify, oneshot};

pub type Shared = Arc<AppState>;

pub struct AppState {
    pub app: AppHandle,
    pub data_dir: PathBuf,
    config_path: PathBuf,
    config: RwLock<Config>,
    pub db: Db,
    pub stoppers: Mutex<HashMap<String, oneshot::Sender<()>>>,
    pub poke: Notify,
    pub inputs_poke: Notify,
    pub input_status: std::sync::Mutex<HashMap<String, crate::inputs::InputStatus>>,
    gh: Mutex<Option<(Gh, String)>>,
    focused: AtomicBool,
}

impl AppState {
    pub fn new(app: AppHandle, config_dir: PathBuf, data_dir: PathBuf) -> Result<Self> {
        let config_path = config_dir.join("config.json");
        Ok(Self {
            app,
            db: Db::open(&data_dir.join("state.sqlite"))?,
            data_dir,
            config: RwLock::new(config::load(&config_path)),
            config_path,
            stoppers: Mutex::new(HashMap::new()),
            poke: Notify::new(),
            inputs_poke: Notify::new(),
            input_status: std::sync::Mutex::new(HashMap::new()),
            gh: Mutex::new(None),
            focused: AtomicBool::new(false),
        })
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    pub async fn save_config(&self, mut cfg: Config) -> Result<()> {
        for t in &mut cfg.targets {
            t.scope = t.scope.trim().trim_matches('/').to_string();
            if t.label.trim().is_empty() {
                t.label = t.scope.clone();
            }
        }
        config::save(&self.config_path, &cfg)?;
        *self.config.write().unwrap() = cfg;
        *self.gh.lock().await = None;
        self.poke.notify_one();
        self.inputs_poke.notify_one();
        Ok(())
    }

    pub fn target(&self, id: &str) -> Option<Target> {
        self.config
            .read()
            .unwrap()
            .targets
            .iter()
            .find(|t| t.id == id)
            .cloned()
    }

    /// The most specific target covering a repo: a repo target wins over its org.
    pub fn target_for_repo(&self, repo: &str) -> Option<Target> {
        let cfg = self.config.read().unwrap();
        cfg.targets
            .iter()
            .filter(|t| t.covers(repo))
            .max_by_key(|t| t.is_repo())
            .cloned()
    }

    async fn client(&self) -> Result<(Gh, String)> {
        let mut guard = self.gh.lock().await;
        if let Some(c) = guard.as_ref() {
            return Ok(c.clone());
        }
        let configured = self
            .config()
            .github_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let token = github::resolve_token(configured.as_deref()).await?;
        let gh = Gh::new(token, configured);
        let viewer = gh.viewer().await?;
        *guard = Some((gh.clone(), viewer.clone()));
        Ok((gh, viewer))
    }

    pub async fn gh(&self) -> Result<Gh> {
        Ok(self.client().await?.0)
    }

    pub async fn viewer(&self) -> Result<String> {
        Ok(self.client().await?.1)
    }

    /// Checks the link with a fresh request, so scopes and limits are current.
    pub async fn github_status(&self) -> github::Status {
        let source = if self
            .config()
            .github_token
            .is_some_and(|t| !t.trim().is_empty())
        {
            "settings"
        } else {
            "gh"
        };
        let checked = async {
            let gh = self.gh().await?;
            let login = gh.viewer().await?;
            anyhow::Ok((gh, login))
        }
        .await;
        match checked {
            Ok((gh, login)) => {
                let health = gh.health();
                github::Status {
                    source,
                    login: Some(login),
                    error: None,
                    missing_scopes: health.missing_scopes(),
                    health: Some(health),
                }
            }
            Err(e) => github::Status {
                source,
                login: None,
                error: Some(format!("{e:#}")),
                missing_scopes: Vec::new(),
                health: None,
            },
        }
    }

    pub async fn gh_token(&self) -> Result<String> {
        github::resolve_token(self.config().github_token.as_deref()).await
    }

    pub fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        let _ = self.app.emit(event, payload);
    }

    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Relaxed);
    }

    /// Notifications are for when you are not looking at Sentinel; while its
    /// window has focus, the app itself shows what is new.
    pub fn is_away(&self) -> bool {
        !self.focused.load(Ordering::Relaxed)
    }

    /// Telegram is for when you are away from the computer: Sentinel is in the
    /// background and there was no keyboard or mouse input for the configured
    /// minutes (which also covers a locked screen). Where idle time can't be
    /// read, an unfocused window counts as away.
    pub async fn is_idle(&self) -> bool {
        if !self.is_away() {
            return false;
        }
        let minutes = u64::from(self.config().telegram.idle_minutes.max(1));
        crate::idle::seconds()
            .await
            .is_none_or(|secs| secs >= minutes * 60)
    }

    pub fn notify(&self, title: &str, body: &str) {
        if !self.is_away() {
            return;
        }
        let _ = self
            .app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
    }

    pub fn require_target(&self, id: &str) -> Result<Target> {
        self.target(id)
            .ok_or_else(|| anyhow!("unknown target {id}"))
    }
}

/// A sector's dashboard: its GitHub sections plus AppSignal errors when an
/// AppSignal input is linked.
pub async fn sector_overview(state: &Shared, target: &Target) -> Result<crate::github::Overview> {
    let gh = state.gh().await?;
    let feed = target.appsignal_input_id.as_deref().and_then(|id| {
        state
            .config()
            .inputs
            .into_iter()
            .find(|i| i.id == id)
            .and_then(|i| match i.source {
                config::InputSource::Feed(f) => Some(f),
                _ => None,
            })
    });
    let (overview, errors) = tokio::join!(gh.overview(target), async {
        match &feed {
            Some(f) => Some(crate::appsignal::app_errors(f, target.appsignal_scope).await),
            None => None,
        }
    });
    let mut overview = overview?;
    match errors {
        Some(Ok(errors)) => overview.errors = Some(errors),
        Some(Err(e)) => overview.errors_error = Some(format!("{e:#}")),
        None => {}
    }
    Ok(overview)
}
