//! Talking to the optional LibreOffice helper running in Termux.
//!
//! The helper listens on 127.0.0.1 only. The app makes a random token the
//! first time, keeps it in its private storage, and passes it to the helper
//! when it starts it; every request carries it. Requests are made from Rust,
//! not from the web view.

use std::io::Read;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

use crate::Shared;

const DEFAULT_PORT: u16 = 47123;
const CONVERT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub port: u16,
    pub token: String,
}

/// The helper settings, made once and kept in the app's private storage.
pub fn config<R: Runtime>(app: &AppHandle<R>) -> Result<Config, String> {
    let path = app.path().app_data_dir().map_err(|e| e.to_string())?.join("helper.json");
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(c) = serde_json::from_slice::<Config>(&bytes) {
            if c.token.len() >= 16 {
                return Ok(c);
            }
        }
    }
    let c = Config { port: DEFAULT_PORT, token: random_token()? };
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, serde_json::to_vec(&c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(c)
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("could not make a token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(2)).timeout(timeout).build()
}

fn url(c: &Config, path: &str) -> String {
    format!("http://127.0.0.1:{}{}", c.port, path)
}

#[derive(Default, Serialize)]
pub struct Health {
    pub running: bool,
    pub warm: bool,
    /// The helper is running but does not accept our token (started by
    /// hand or by an older install).
    pub wrong_token: bool,
}

pub fn health(c: &Config) -> Health {
    match agent(Duration::from_secs(3)).get(&url(c, "/health")).set("X-Surgery-Token", &c.token).call() {
        Ok(resp) => {
            #[derive(Deserialize)]
            struct H {
                warm: bool,
            }
            let warm = resp
                .into_string()
                .ok()
                .and_then(|body| serde_json::from_str::<H>(&body).ok())
                .is_some_and(|h| h.warm);
            Health { running: true, warm, wrong_token: false }
        }
        Err(ureq::Error::Status(401, _)) => Health { running: true, warm: false, wrong_token: true },
        Err(_) => Health::default(),
    }
}

/// Converts an Office file to PDF with the helper.
pub fn to_pdf(c: &Config, bytes: &[u8], ext: &str) -> Result<Vec<u8>, String> {
    to_pdf_counted(c, bytes, ext).map(|(pdf, _)| pdf)
}

/// Like [`to_pdf`], also saying how many pieces of handwriting could not be
/// drawn (they have no picture of themselves in the file).
///
/// LibreOffice drops handwriting (pen strokes) in Word and PowerPoint
/// files, so a copy with each piece's own picture in its place is sent
/// instead. The user's file is not changed.
pub fn to_pdf_counted(c: &Config, bytes: &[u8], ext: &str) -> Result<(Vec<u8>, usize), String> {
    let office = matches!(ext, "docx" | "docm" | "dotx" | "pptx" | "pptm" | "potx" | "ppsx");
    let drawable = if office { doc_core::ooxml::ink::drawable(bytes).ok() } else { None };
    let not_drawn = drawable.as_ref().map_or(0, |d| d.not_drawn);
    let bytes = drawable.as_ref().and_then(|d| d.bytes.as_deref()).unwrap_or(bytes);
    let resp = agent(CONVERT_TIMEOUT)
        .post(&url(c, &format!("/convert?ext={ext}&to=pdf")))
        .set("X-Surgery-Token", &c.token)
        .send_bytes(bytes)
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "the helper did not accept this app's key; stop it in Termux and start it again from the app".to_owned(),
            ureq::Error::Status(_, r) => format!("the helper could not convert this file: {}", r.into_string().unwrap_or_default()),
            ureq::Error::Transport(_) => "the helper is not running; tap Start helper".to_owned(),
        })?;
    let mut out = Vec::new();
    resp.into_reader().take(1 << 30).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if !out.starts_with(b"%PDF") {
        return Err("the helper returned something that is not a PDF".into());
    }
    Ok((out, not_drawn))
}

#[derive(Serialize)]
pub struct Status {
    pub available: bool,
    pub termux_installed: bool,
    pub permission: bool,
    pub running: bool,
    pub warm: bool,
    pub wrong_token: bool,
}

/// Is the helper there, and running?
#[tauri::command]
pub async fn helper_status<R: Runtime>(app: AppHandle<R>) -> Result<Status, String> {
    crate::blocking(move || {
        let c = config(&app)?;
        let h = health(&c);
        let (termux_installed, permission) = availability(&app);
        Ok(Status { available: cfg!(target_os = "android") || h.running, termux_installed, permission, running: h.running, warm: h.warm, wrong_token: h.wrong_token })
    })
    .await
}

#[derive(Serialize)]
pub struct Started {
    pub running: bool,
    pub asked_permission: bool,
}

/// Starts the helper in Termux and waits (up to 40 s) until it answers.
#[tauri::command]
pub async fn helper_start<R: Runtime>(app: AppHandle<R>) -> Result<Started, String> {
    crate::blocking(move || {
        let c = config(&app)?;
        if health(&c).running {
            return Ok(Started { running: true, asked_permission: false });
        }
        let asked = start_in_termux(&app, &c)?;
        if asked {
            return Ok(Started { running: false, asked_permission: true });
        }
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            if health(&c).running {
                return Ok(Started { running: true, asked_permission: false });
            }
            // Termux reports when the helper stopped or could not run.
            if let Some(said) = termux_said(&app) {
                return Err(why_not_started(&said));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err(match termux_said(&app) {
            Some(said) => why_not_started(&said),
            None => "Termux did not start the helper within 40 seconds and did not say why. Open Termux and run: surgery-helper --token 0123456789abcdef0123 --port 47999 to see what it prints.".into(),
        })
    })
    .await
}

#[cfg(target_os = "android")]
fn availability<R: Runtime>(app: &AppHandle<R>) -> (bool, bool) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct A {
        termux_installed: bool,
        permission: bool,
    }
    let state = app.state::<Shared<R>>();
    state
        .android
        .run_mobile_plugin::<A>("helperAvailability", ())
        .map(|a| (a.termux_installed, a.permission))
        .unwrap_or((false, false))
}

#[cfg(not(target_os = "android"))]
fn availability<R: Runtime>(_app: &AppHandle<R>) -> (bool, bool) {
    (false, false)
}

/// Returns true when Android had to ask for the permission first.
/// A message for the user from what Termux reported.
fn why_not_started(said: &str) -> String {
    let hint = if said.contains("allow-external-apps") {
        " The helper is not installed yet: tap Copy below, then Open Termux, paste the line and press Enter. When it says Done, come back and try again."
    } else if said.contains("No such file") || said.contains("not found") || said.contains("not installed") {
        " Part of the helper is missing: run the install line in Termux again."
    } else {
        ""
    };
    format!("The helper did not start. Termux said: {said}{hint}")
}

#[cfg(target_os = "android")]
fn termux_said<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    #[derive(Deserialize)]
    struct R2 {
        result: Option<String>,
    }
    let state = app.state::<Shared<R>>();
    state.android.run_mobile_plugin::<R2>("helperResult", ()).ok().and_then(|r| r.result)
}

#[cfg(not(target_os = "android"))]
fn termux_said<R: Runtime>(_app: &AppHandle<R>) -> Option<String> {
    None
}

/// Opens Termux (to paste the install line).
#[tauri::command]
pub async fn open_termux<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    crate::blocking(move || open_termux_app(&app)).await
}

#[cfg(target_os = "android")]
fn open_termux_app<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let state = app.state::<Shared<R>>();
    let _: serde_json::Value = state.android.run_mobile_plugin("openTermux", ()).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn open_termux_app<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
    Err("Termux is on the tablet".into())
}

#[cfg(target_os = "android")]
fn start_in_termux<R: Runtime>(app: &AppHandle<R>, c: &Config) -> Result<bool, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        port: u16,
        token: &'a str,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct R2 {
        asked_permission: bool,
    }
    let state = app.state::<Shared<R>>();
    let r: R2 = state
        .android
        .run_mobile_plugin("startHelper", Args { port: c.port, token: &c.token })
        .map_err(|e| e.to_string())?;
    Ok(r.asked_permission)
}

#[cfg(not(target_os = "android"))]
fn start_in_termux<R: Runtime>(_app: &AppHandle<R>, c: &Config) -> Result<bool, String> {
    Err(format!(
        "Start the helper yourself: surgery-helper --token {} --port {}",
        c.token, c.port
    ))
}
