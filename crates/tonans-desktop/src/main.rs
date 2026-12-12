//! Tonans in a native window.
//!
//! The loopback server in `tonans-app` runs on a thread in this process, and a webview
//! shows the UI it serves: the operating system's own web engine, in a window of a wisp
//! app, through the wisp-webview add-on. There is one UI and one server, so the window has
//! the same security envelope as the HTTP smoke test exercises: loopback only, a per-launch
//! token, the `Host` and `Origin` checks, and the strict CSP. See `docs/SECURITY.md`.
//!
//! # What this file adds to that envelope
//!
//! * The token reaches the page through an initialization script, not a URL. It is
//!   never printed and never appears in an address, a history entry, or a log.
//! * The webview may only navigate within this launch's loopback origin. Everything
//!   else is refused, and no page opens a second window; a link the user asks to open
//!   goes to the operating system.
//! * The page can ask for a native dialog, but it can never name a path or a URL. Paths
//!   come from the dialog the user answers; links come from a fixed list here.
//! * The commands below answer only a page on this launch's exact origin, port included.
//!   A call from anywhere else gets no answer at all.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tonans_app::server::Server;
use tonans_app::state::AppState;
use tonans_app::{default_workspace, demo};
use tonans_core::error::Error;
use tonans_core::store::{write_atomically, write_user_file, Workspace};
use tonans_core::version::{APP_VERSION, MODEL_VERSION, PRODUCT_NAME, SOURCE_URL, SUPPORT_EMAIL};
use wisp::desktop::FileDialog;
use wisp::prelude::*;
use wisp_webview::{same_origin, Event, Invoke, Webview, WebviewOptions};

const HELP: &str = "\
Tonans — microgrid scenario workbench

  tonans-desktop [--workspace <DIR>]     Open the application window
  tonans-desktop --version
  tonans-desktop --help

The window shows the Tonans interface, served in-process on 127.0.0.1. Nothing is sent
anywhere. Results are planning estimates for human review.

Draconitic Labs — support@draconitic.com
";

/// The application id. Desktops connect a window to its launcher and icon through it:
/// on Linux it names the program, and so the Wayland app id and the X11 window class.
const APP_ID: &str = "com.draconiticlabs.tonans";

/// The quit dialog's safe answer, which Enter gives.
const KEEP_WORKING: &str = "Keep working";
/// The quit dialog's answer that loses work. Only a click on it gives it.
const QUIT_WITHOUT_SAVING: &str = "Quit without saving";
/// The quit dialog's answer to Escape and to closing the dialog, which also keeps working.
const CANCEL_QUITTING: &str = "Cancel";

/// An error, in the shape the UI already shows for API errors.
#[derive(Debug, Serialize)]
struct CommandError {
    code: String,
    message: String,
}

impl From<Error> for CommandError {
    fn from(error: Error) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
        }
    }
}

impl CommandError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

/// What a command gives the page: a JSON value, or an error.
type Answer = Result<Value, CommandError>;

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// `set_unsaved`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unsaved {
    unsaved: bool,
}

/// `save_artifact`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactArgs {
    project: String,
    key: String,
    artifact: String,
}

/// `save_bundle`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleArgs {
    project: String,
    key: String,
    artifacts: Vec<String>,
}

/// `reveal_bundle`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleRef {
    project: String,
    key: String,
}

/// `open_link`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkArgs {
    link: String,
}

/// A call's arguments, which must be exactly the command's.
fn arguments<T: DeserializeOwned>(call: &Invoke) -> Result<T, CommandError> {
    serde_json::from_str(&call.args).map_err(|e| {
        CommandError::new(
            "desktop.bad_arguments",
            format!(
                "{} was called with arguments it does not take: {e}",
                call.command
            ),
        )
    })
}

/// Save one export artifact wherever the user says.
///
/// Answers the path written, or null if the user cancelled. The page names the artifact
/// and the operating-system dialog names the destination: the page never supplies a
/// path. Every name is validated by the workspace, so this cannot read outside it.
fn save_artifact(workspace: &Workspace, args: ArtifactArgs) -> Answer {
    let bytes = workspace.read_export(&args.project, &args.key, &args.artifact)?;
    let chosen = FileDialog::new()
        .title(format!("Save {}", args.artifact))
        .file_name(&args.artifact)
        .save();
    write_chosen(chosen, &bytes)
}

/// Copy a whole export bundle into a new folder inside one the user picks.
///
/// The new folder must not already exist: a bundle is evidence, and copying one over
/// another would leave a mix of two runs under one set of checksums.
fn save_bundle(workspace: &Workspace, args: BundleArgs) -> Answer {
    // Read everything first, so a bad name fails before anything is written.
    let files = read_bundle(workspace, &args.project, &args.key, &args.artifacts)?;

    let chosen = FileDialog::new()
        .title("Choose where to save the bundle")
        .directory(true)
        .open()
        .map_err(dialog_failed)?;
    let Some(parent) = chosen.into_iter().next() else {
        return Ok(Value::Null);
    };

    let destination = parent.join(bundle_folder_name(&args.project, &args.key));
    std::fs::create_dir(&destination).map_err(|e| {
        CommandError::new(
            "desktop.bundle_folder",
            format!(
                "could not create {}: {e}. Choose another location.",
                destination.display()
            ),
        )
    })?;
    for (artifact, bytes) in &files {
        // `read_export` accepted these names, which rules out separators and traversal.
        write_atomically(&destination.join(artifact), bytes)?;
    }
    Ok(Value::String(destination.display().to_string()))
}

/// Read the named artifacts of a bundle.
///
/// The bundle's own manifest is always read first, so `project` and `key` are validated
/// by the workspace even when `artifacts` is empty. The caller joins them onto a folder
/// the user picked, and `Path::join` with an absolute path discards that folder.
fn read_bundle(
    workspace: &Workspace,
    project: &str,
    key: &str,
    artifacts: &[String],
) -> Result<Vec<(String, Vec<u8>)>, Error> {
    workspace.read_export(project, key, "provenance.json")?;
    artifacts
        .iter()
        .map(|artifact| {
            Ok((
                artifact.clone(),
                workspace.read_export(project, key, artifact)?,
            ))
        })
        .collect()
}

/// Save the blank interval-data template wherever the user says.
fn save_csv_template() -> Answer {
    let chosen = FileDialog::new()
        .title("Save the CSV template")
        .file_name(tonans_core::csvimport::TEMPLATE_FILE_NAME)
        .filter("CSV", &["*.csv"])
        .save();
    write_chosen(chosen, tonans_core::csvimport::TEMPLATE_CSV.as_bytes())
}

/// Show an export bundle in the file manager.
fn reveal_bundle(workspace: &Workspace, args: BundleRef) -> Answer {
    // Proves the bundle exists, and validates both names, before anything is shown.
    workspace.read_export(&args.project, &args.key, "provenance.json")?;
    let directory = workspace.export_dir(&args.project, &args.key)?;
    // Where the desktop has no file-manager service to select the file, this opens the
    // folder with its default handler instead.
    wisp::desktop::reveal(&directory.join("report.html"))
        .map_err(|e| CommandError::new("desktop.reveal_failed", e.to_string()))?;
    Ok(Value::Null)
}

/// Open one of the application's own links with the operating system's handler.
fn open_link(args: LinkArgs) -> Answer {
    let target = link_target(&args.link).ok_or_else(|| {
        CommandError::new(
            "desktop.unknown_link",
            format!("no link named '{}'", args.link),
        )
    })?;
    wisp::desktop::open_uri(&target)
        .map_err(|e| CommandError::new("desktop.open_failed", e.to_string()))?;
    Ok(Value::Null)
}

/// The links the application may open, by name. The page names one; it cannot supply
/// a URL, so it cannot use this to open anything else.
fn link_target(name: &str) -> Option<String> {
    match name {
        "support" => Some(format!("mailto:{SUPPORT_EMAIL}")),
        "source" => Some(SOURCE_URL.to_string()),
        _ => None,
    }
}

fn dialog_failed(error: io::Error) -> CommandError {
    CommandError::new("desktop.dialog_failed", error.to_string())
}

fn write_chosen(chosen: io::Result<Option<PathBuf>>, bytes: &[u8]) -> Answer {
    let Some(path) = chosen.map_err(dialog_failed)? else {
        return Ok(Value::Null);
    };
    write_user_file(&path, bytes)?;
    Ok(Value::String(path.display().to_string()))
}

/// The folder a saved bundle goes in: readable, and tied to the bundle it holds.
fn bundle_folder_name(project: &str, key: &str) -> String {
    let short: String = key.chars().take(12).collect();
    format!("{project} {short}")
}

// ---------------------------------------------------------------------------
// The webview's boundary
// ---------------------------------------------------------------------------

/// The script that hands the page its token.
///
/// It runs before the page's own script on every load in the main frame, which is what
/// keeps a reload working, and it checks the origin itself so that it cannot give the
/// token to anything else even if a navigation guard were to fail.
fn bootstrap_script(origin: &str, token: &str) -> String {
    let boot = serde_json::json!({ "token": token, "desktop": true });
    let origin = Value::String(origin.to_string());
    format!("if (window.location.origin === {origin}) {{ window.__TONANS_BOOT__ = {boot}; }}")
}

/// On the NVIDIA driver, WebKitGTK's DMA-BUF renderer cannot allocate its buffers
/// (`Failed to create GBM buffer`) and the window stays blank under X11; it also crawls
/// under Wayland. Forcing shared-memory buffers fixes both. Every other driver keeps
/// WebKit's defaults, and setting either variable yourself keeps your choice:
/// `WEBKIT_DISABLE_DMABUF_RENDERER=0` is the way to ask for WebKit's own behaviour.
fn webkit_override(
    nvidia_driver: bool,
    disable_dmabuf_set: bool,
    force_shm_set: bool,
) -> Option<(&'static str, &'static str)> {
    (nvidia_driver && !disable_dmabuf_set && !force_shm_set)
        .then_some(("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1"))
}

fn prepare_webview_environment() {
    if let Some((name, value)) = webkit_override(
        std::path::Path::new("/proc/driver/nvidia/version").exists(),
        std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some(),
        std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_some(),
    ) {
        // Before any other thread exists, which is what makes this sound.
        std::env::set_var(name, value);
    }
}

// ---------------------------------------------------------------------------
// The quit dialog
// ---------------------------------------------------------------------------

/// An answer to the quit dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuitAnswer {
    KeepWorking,
    QuitWithoutSaving,
    Cancel,
}

/// What a key does in the quit dialog. Enter keeps working and Escape cancels; no key
/// discards, so only a deliberate click loses work.
fn quit_dialog_key(key: &Key) -> Option<QuitAnswer> {
    match key {
        Key::Enter => Some(QuitAnswer::KeepWorking),
        Key::Escape => Some(QuitAnswer::Cancel),
        _ => None,
    }
}

/// Whether an answer to the quit dialog means the user chose to lose their work.
fn discards_unsaved_work(answer: QuitAnswer) -> bool {
    answer == QuitAnswer::QuitWithoutSaving
}

// ---------------------------------------------------------------------------
// The application
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum Msg {
    Web(Event),
    /// A command that ran on a worker thread has its answer.
    Answered {
        id: u64,
        ok: bool,
        json: String,
    },
    /// The server stopped by itself.
    ServerStopped {
        failed: bool,
    },
    Quit(QuitAnswer),
    /// The reason Tonans could not start has been read.
    StartupErrorRead,
}

/// `answer` as the message that settles call `id`.
fn answered(id: u64, answer: Answer) -> Msg {
    let (ok, json) = match answer {
        Ok(value) => (true, value.to_string()),
        Err(error) => (false, serde_json::to_string(&error).unwrap_or_default()),
    };
    Msg::Answered { id, ok, json }
}

/// The running server.
struct Shell {
    /// The server's state: the workspace, and the flag that stops it.
    state: Arc<AppState>,
    /// The thread the server runs on, so exit can wait briefly for it.
    thread: Option<JoinHandle<()>>,
}

impl Drop for Shell {
    /// Stop the server, and give a write in progress a moment to finish.
    ///
    /// Project and export writes are atomic, so a process exiting mid-write leaves the old
    /// file intact either way. This is only the courtesy of not abandoning a temporary
    /// file. It is bounded, because a long sensitivity study must not hold the app open.
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            for _ in 0..30 {
                if thread.is_finished() {
                    let _ = thread.join();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

struct Desktop {
    /// `--workspace`, until the window opens.
    workspace: Option<PathBuf>,
    /// The process's exit status, which `main` returns once the loop ends.
    exit: Rc<Cell<u8>>,
    shell: Option<Shell>,
    web: Option<Webview>,
    /// Whether the page holds edits it has not saved. Starts false, so a page that never
    /// loaded can always be closed.
    unsaved: bool,
    quit_dialog: Option<WindowId>,
    /// The window saying why Tonans could not start, and what it says.
    startup_error: Option<(WindowId, String)>,
}

impl Desktop {
    /// Start the server and open the window onto it.
    fn open(&mut self, cx: &mut Ctx<Msg>) -> Result<(), Error> {
        let root = match self.workspace.take() {
            Some(root) => root,
            None => default_workspace()?,
        };
        let workspace = Workspace::open(root)?;
        // WebView2 keeps a small file of its own even in incognito mode. It goes in the
        // workspace, so the one folder documented in docs/PRIVACY.md stays the truth.
        let webview_data = workspace.root().join("webview");
        // The same first-launch demonstration project the command installs, through the
        // same importer.
        demo::ensure_installed(&workspace)?;
        let server = Server::bind(workspace, 0)?;

        let origin = format!("http://{}", server.address);
        let options = WebviewOptions::new(
            format!("{PRODUCT_NAME} — Microgrid Scenario Workbench"),
            format!("{origin}/"),
        )
        .size(1360.0, 860.0)
        .min_size(960.0, 600.0)
        .app_id(APP_ID)
        // Nothing the webview does is written to disk: no site data, no cache.
        .incognito(true)
        .data_dir(webview_data)
        .init_script(bootstrap_script(&origin, &server.state.token));
        // Navigation, and the commands, are this launch's exact origin's alone.
        let allow = move |url: &str| same_origin(url, &origin);
        let web =
            Webview::open(options, allow, cx.proxy(), Msg::Web).map_err(|e| Error::UnsafePath {
                code: "desktop.window",
                message: format!("could not open the window: {e}"),
            })?;

        let state = Arc::clone(&server.state);
        let proxy = cx.proxy();
        let thread = std::thread::spawn(move || {
            let outcome = server.serve();
            if let Err(error) = &outcome {
                eprintln!("tonans: [{}] {error}", error.code());
            }
            // The server is the application. If it stopped by itself the window is dead
            // weight, so take the window with it.
            proxy.send(Msg::ServerStopped {
                failed: outcome.is_err(),
            });
        });
        self.shell = Some(Shell {
            state,
            thread: Some(thread),
        });
        self.web = Some(web);
        Ok(())
    }

    /// Answer a call from the page. Anything that waits on the user or the desktop runs
    /// on a worker thread, so the window stays responsive.
    fn call(&mut self, call: Invoke, cx: &mut Ctx<Msg>) {
        let (Some(web), Some(shell)) = (&self.web, &self.shell) else {
            return;
        };
        let id = call.id;
        let state = Arc::clone(&shell.state);
        let answer = match call.command.as_str() {
            // Closing by the same route as the close button.
            "quit" => {
                web.request_close();
                Ok(Value::Null)
            }
            "set_unsaved" => arguments::<Unsaved>(&call).map(|args| {
                self.unsaved = args.unsaved;
                Value::Null
            }),
            "save_artifact" => {
                return cx.spawn(move || {
                    answered(
                        id,
                        arguments(&call).and_then(|args| save_artifact(&state.workspace, args)),
                    )
                })
            }
            "save_bundle" => {
                return cx.spawn(move || {
                    answered(
                        id,
                        arguments(&call).and_then(|args| save_bundle(&state.workspace, args)),
                    )
                })
            }
            "save_csv_template" => return cx.spawn(move || answered(id, save_csv_template())),
            "reveal_bundle" => {
                return cx.spawn(move || {
                    answered(
                        id,
                        arguments(&call).and_then(|args| reveal_bundle(&state.workspace, args)),
                    )
                })
            }
            "open_link" => {
                return cx.spawn(move || answered(id, arguments(&call).and_then(open_link)))
            }
            other => Err(CommandError::new(
                "desktop.unknown_command",
                format!("no command named '{other}'"),
            )),
        };
        self.settle(answered(id, answer));
    }

    fn settle(&self, answer: Msg) {
        if let (Some(web), Msg::Answered { id, ok, json }) = (&self.web, answer) {
            if ok {
                web.resolve(id, &json);
            } else {
                web.reject(id, &json);
            }
        }
    }

    /// Closing the window ends the application; closing it over unsaved edits asks first.
    fn close_requested(&mut self, cx: &mut Ctx<Msg>) {
        if !self.unsaved {
            if let Some(web) = &mut self.web {
                web.close();
            }
            return;
        }
        if self.quit_dialog.is_none() {
            let dialog = WindowOptions::new("Quit without saving?")
                .size(480.0, 170.0)
                .resizable(false)
                .app_id(APP_ID);
            self.quit_dialog = Some(cx.open_window(dialog));
        }
    }

    fn quit_answered(&mut self, answer: QuitAnswer, cx: &mut Ctx<Msg>) {
        if let Some(dialog) = self.quit_dialog.take() {
            cx.close_window(dialog);
        }
        if discards_unsaved_work(answer) {
            self.unsaved = false;
            if let Some(web) = &mut self.web {
                web.close();
            }
        }
    }

    fn show_startup_error(&mut self, error: &Error, cx: &mut Ctx<Msg>) {
        eprintln!("tonans-desktop: [{}] {error}", error.code());
        let window = WindowOptions::new("Tonans could not start")
            .size(520.0, 220.0)
            .resizable(false)
            .app_id(APP_ID);
        let text = format!("{error}\n\n[{}]", error.code());
        self.startup_error = Some((cx.open_window(window), text));
    }

    fn give_up(&mut self, cx: &mut Ctx<Msg>) {
        self.exit.set(1);
        cx.quit();
    }
}

impl App for Desktop {
    type Message = Msg;

    fn init(&mut self, cx: &mut Ctx<Msg>) {
        if let Err(error) = self.open(cx) {
            self.show_startup_error(&error, cx);
        }
    }

    /// The native windows are dark, as the interface is.
    fn theme(&self) -> Theme {
        Theme::dark()
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx<Msg>) {
        match msg {
            Msg::Web(Event::Invoke(call)) => self.call(call, cx),
            Msg::Web(Event::CloseRequested) => self.close_requested(cx),
            Msg::Web(Event::Closed) => cx.quit(),
            Msg::Web(Event::Failed(why)) => eprintln!("tonans-desktop: the web engine: {why}"),
            // Only the events above can start a command or change the app lifecycle.
            Msg::Web(_) => {}
            answer @ Msg::Answered { .. } => self.settle(answer),
            Msg::ServerStopped { failed } => {
                self.exit.set(u8::from(failed));
                cx.quit();
            }
            Msg::Quit(answer) => self.quit_answered(answer, cx),
            Msg::StartupErrorRead => self.give_up(cx),
        }
    }

    fn view(&self, window: WindowId) -> Element<Msg> {
        if let Some((_, text_of_error)) = self.startup_error.as_ref().filter(|(w, _)| *w == window)
        {
            return col![
                text("Tonans could not start").size(17.0).bold(),
                text(text_of_error.clone()),
                row![button("Close").on_press(Msg::StartupErrorRead)],
            ]
            .gap(12.0)
            .padding(20.0)
            .into();
        }
        // The quit dialog. The safe answer comes first and takes Enter; the discarding one
        // is never what a key gives.
        col![
            text("Quit without saving?").size(17.0).bold(),
            text("This project has changes you have not saved. They are lost if you quit now."),
            row![
                button(KEEP_WORKING).on_press(Msg::Quit(QuitAnswer::KeepWorking)),
                button(QUIT_WITHOUT_SAVING)
                    .danger()
                    .on_press(Msg::Quit(QuitAnswer::QuitWithoutSaving)),
                button(CANCEL_QUITTING)
                    .secondary()
                    .on_press(Msg::Quit(QuitAnswer::Cancel)),
            ]
            .gap(8.0),
        ]
        .gap(12.0)
        .padding(20.0)
        .into()
    }

    fn on_key(&mut self, key: &KeyEvent, window: WindowId) -> Option<Msg> {
        if self.quit_dialog == Some(window) {
            return quit_dialog_key(&key.key).map(Msg::Quit);
        }
        if self
            .startup_error
            .as_ref()
            .is_some_and(|(w, _)| *w == window)
            && matches!(key.key, Key::Enter | Key::Escape)
        {
            return Some(Msg::StartupErrorRead);
        }
        None
    }

    fn close_requested(&mut self, window: WindowId, cx: &mut Ctx<Msg>) -> bool {
        if self.quit_dialog == Some(window) {
            // Closing the dialog keeps working.
            self.quit_dialog = None;
        } else if self
            .startup_error
            .as_ref()
            .is_some_and(|(w, _)| *w == window)
        {
            self.give_up(cx);
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    workspace: Option<PathBuf>,
    help: bool,
    version: bool,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => options.help = true,
                "--version" | "-V" => options.version = true,
                "--workspace" => {
                    let value = args.next().ok_or("--workspace needs a value")?;
                    options.workspace = Some(PathBuf::from(value));
                }
                other => return Err(format!("unknown argument '{other}'. Try --help.")),
            }
        }
        Ok(options)
    }
}

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("tonans-desktop: {message}");
            return ExitCode::FAILURE;
        }
    };
    if options.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if options.version {
        println!("{PRODUCT_NAME} {APP_VERSION} (model {MODEL_VERSION})");
        return ExitCode::SUCCESS;
    }

    prepare_webview_environment();

    let exit = Rc::new(Cell::new(0));
    let app = Desktop {
        workspace: options.workspace,
        exit: Rc::clone(&exit),
        shell: None,
        web: None,
        unsaved: false,
        quit_dialog: None,
        startup_error: None,
    };
    // The loop ends when the app quits, and drops the app, which stops the server.
    if let Err(error) = wisp::run_until_quit(app) {
        eprintln!("tonans-desktop: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::from(exit.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_memory_is_forced_on_nvidia_and_never_over_the_users_choice() {
        let force = Some(("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1"));
        assert_eq!(webkit_override(true, false, false), force);
        // Other drivers keep WebKit's defaults.
        assert_eq!(webkit_override(false, false, false), None);
        // Setting either variable, to anything, is the user's choice.
        assert_eq!(webkit_override(true, true, false), None);
        assert_eq!(webkit_override(true, false, true), None);
        assert_eq!(webkit_override(true, true, true), None);
    }

    #[test]
    fn navigation_is_confined_to_this_launchs_origin() {
        let origin = "http://127.0.0.1:43210";
        let allowed = |url: &str| same_origin(url, origin);
        assert!(allowed("http://127.0.0.1:43210/"));
        assert!(allowed("http://127.0.0.1:43210/anything?else#here"));
        assert!(!allowed("http://127.0.0.1:43211/"), "another port");
        assert!(!allowed("http://127.0.0.1:432101/"), "a longer port");
        assert!(!allowed("https://127.0.0.1:43210/"), "another scheme");
        assert!(!allowed("http://localhost:43210/"), "another host");
        assert!(!allowed("http://127.0.0.1.evil.test:43210/"));
        assert!(!allowed("http://127.0.0.1:43210@evil.test/"));
        assert!(!allowed("https://example.com/"));
        assert!(!allowed("file:///etc/passwd"));
        assert!(!allowed("about:blank"));
    }

    #[test]
    fn the_token_is_handed_over_only_on_our_own_origin() {
        let script = bootstrap_script("http://127.0.0.1:43210", "abc123");
        assert!(script.starts_with(r#"if (window.location.origin === "http://127.0.0.1:43210")"#));
        assert!(script.contains(r#""token":"abc123""#));
    }

    #[test]
    fn the_page_can_only_name_links_it_cannot_supply_them() {
        assert!(link_target("support").unwrap().starts_with("mailto:"));
        assert!(link_target("source")
            .unwrap()
            .starts_with("https://github.com/"));
        assert_eq!(link_target("https://example.com/"), None);
        assert_eq!(link_target("file:///etc/passwd"), None);
        assert_eq!(link_target(""), None);
    }

    #[test]
    fn a_call_takes_exactly_its_commands_arguments() {
        let call = |args: &str| Invoke {
            id: 1,
            command: "open_link".into(),
            args: args.into(),
        };
        let args: LinkArgs = arguments(&call(r#"{"link":"support"}"#)).unwrap();
        assert_eq!(args.link, "support");
        for bad in [
            "null",
            "{}",
            r#"{"link":7}"#,
            r#"{"link":"support","url":"https://example.com/"}"#,
        ] {
            let error = arguments::<LinkArgs>(&call(bad)).err().unwrap();
            assert_eq!(error.code, "desktop.bad_arguments", "{bad}");
        }
    }

    #[test]
    fn answers_reach_the_page_in_the_uis_shapes() {
        let Msg::Answered { id, ok, json } = answered(7, Ok(Value::String("/x".into()))) else {
            unreachable!()
        };
        assert_eq!((id, ok, json.as_str()), (7, true, r#""/x""#));
        let Msg::Answered { ok, json, .. } = answered(8, Ok(Value::Null)) else {
            unreachable!()
        };
        assert_eq!((ok, json.as_str()), (true, "null"));
        let error = CommandError::new("desktop.unknown_link", "no link named 'x'");
        let Msg::Answered { ok, json, .. } = answered(9, Err(error)) else {
            unreachable!()
        };
        assert!(!ok);
        let error: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(error["code"], "desktop.unknown_link");
        assert_eq!(error["message"], "no link named 'x'");
    }

    #[test]
    fn only_clicking_the_discard_button_discards_work() {
        assert!(discards_unsaved_work(QuitAnswer::QuitWithoutSaving));
        assert!(!discards_unsaved_work(QuitAnswer::KeepWorking));
        assert!(!discards_unsaved_work(QuitAnswer::Cancel));
        // Enter keeps working and Escape cancels; no key gives the discarding answer.
        assert_eq!(quit_dialog_key(&Key::Enter), Some(QuitAnswer::KeepWorking));
        assert_eq!(quit_dialog_key(&Key::Escape), Some(QuitAnswer::Cancel));
        for key in [Key::Tab, Key::Space, Key::Backspace, Key::Delete] {
            assert_eq!(quit_dialog_key(&key), None, "{key:?}");
        }
    }

    #[test]
    fn the_menu_entry_is_named_after_the_app_id() {
        // Under Wayland the desktop connects a window to its launcher and icon through a
        // `.desktop` file named after the app id. If they differ, the window gets a
        // generic icon and the taskbar cannot match it to its launcher.
        // The include! path itself is half of this check: the file must have this name.
        assert_eq!(APP_ID, "com.draconiticlabs.tonans");
        let entry = include_str!("../../../packaging/linux/com.draconiticlabs.tonans.desktop");
        // Line by line, because a Windows checkout has CRLF endings and `include_str!`
        // keeps them.
        let has_line = |text: &str, wanted: String| text.lines().any(|line| line == wanted);
        assert!(has_line(entry, format!("Icon={APP_ID}")), "{entry}");
        assert!(
            has_line(entry, format!("StartupWMClass={APP_ID}")),
            "{entry}"
        );
        let installer = include_str!("../../../scripts/install-desktop.sh");
        assert!(has_line(installer, format!("APP_ID=\"{APP_ID}\"")));
        let packager = include_str!("../../../packaging/linux/package.sh");
        assert!(has_line(packager, format!("APP_ID=\"{APP_ID}\"")));
    }

    #[cfg(unix)]
    #[test]
    fn scripts_run_directly_are_executable() {
        use std::os::unix::fs::PermissionsExt;
        // A fresh clone gets the mode recorded in git, so in CI this checks the commit.
        for script in ["scripts/install-desktop.sh", "packaging/linux/package.sh"] {
            let path = format!("{}/../../{script}", env!("CARGO_MANIFEST_DIR"));
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o755, 0o755, "{script} is not executable");
        }
    }

    #[test]
    fn a_bundle_folder_name_cannot_carry_a_path_out_of_the_chosen_folder() {
        let root = std::env::temp_dir().join(format!(
            "tonans-desktop-test-{}-{}",
            std::process::id(),
            tonans_app::token::opaque_id()
        ));
        let workspace = Workspace::open(&root).unwrap();
        let directory = workspace.export_dir("Site", "abc123").unwrap();
        std::fs::write(directory.join("provenance.json"), b"{}").unwrap();

        // Even with no artifacts named, a hostile project or key is refused, before the
        // name reaches `Path::join`.
        for (project, key) in [
            ("/tmp/tonans-escape", "abc123"),
            ("../../tonans-escape", "abc123"),
            ("Site", "/tmp/tonans-escape"),
            ("Site", "../.."),
            ("Site", "missing"),
        ] {
            assert!(
                read_bundle(&workspace, project, key, &[]).is_err(),
                "{project} {key}"
            );
        }
        assert!(read_bundle(&workspace, "Site", "abc123", &["/etc/passwd".to_string()]).is_err());
        assert!(read_bundle(&workspace, "Site", "abc123", &["../x".to_string()]).is_err());

        let files = read_bundle(
            &workspace,
            "Site",
            "abc123",
            &["provenance.json".to_string()],
        )
        .unwrap();
        assert_eq!(files[0].1, b"{}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_saved_bundle_folder_is_named_after_its_project_and_key() {
        assert_eq!(
            bundle_folder_name("Warehouse 3", "0123456789abcdef"),
            "Warehouse 3 0123456789ab"
        );
    }

    #[test]
    fn arguments_are_parsed_and_unknown_ones_refused() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(|s| (*s).to_string()));
        assert_eq!(parse(&[]).unwrap(), Options::default());
        assert_eq!(
            parse(&["--workspace", "W"]).unwrap().workspace,
            Some(PathBuf::from("W"))
        );
        assert!(parse(&["--version"]).unwrap().version);
        assert!(parse(&["--help"]).unwrap().help);
        assert!(parse(&["--workspace"]).is_err());
        // The browser-launching flag of the old command never existed here.
        assert!(parse(&["--no-browser"]).is_err());
    }
}
