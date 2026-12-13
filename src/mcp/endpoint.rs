//! The MCP endpoint inside the running app and the `--mcp` bridge to it.
//!
//! While the Settings switch is on, the app listens on a local named pipe
//! (Windows) or Unix socket (Linux, macOS) that only the current user can
//! open, and answers each connection with [`super::serve`]. `--mcp` opens
//! no window: it connects to that endpoint and forwards standard input and
//! output both ways. There is no network listener: what the tools read
//! reaches only the client that started the bridge.

use super::Readers;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
/// What the Linux and macOS endpoints share.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use windows as sys;

/// Ends a connection from any thread: its pending and later reads end as
/// at the end of input.
pub type Closer = Arc<dyn Fn() + Send + Sync>;

/// One open connection to or from the endpoint, its two directions usable
/// from two threads.
pub struct Link {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub close: Closer,
}

/// The endpoint's address for the current user: the pipe's name or the
/// socket's path. None when the system gives no folder for it.
pub fn address() -> Option<PathBuf> {
    sys::address()
}

/// A connection to the endpoint at `address`, if the app answers there.
pub fn connect(address: &Path) -> io::Result<Link> {
    sys::connect(address)
}

/// A unique address for one test.
#[cfg(test)]
pub(crate) fn test_address() -> PathBuf {
    sys::test_address()
}

/// Removes what [`test_address`] left.
#[cfg(test)]
pub(crate) fn forget_test_address(address: &Path) {
    sys::forget_test_address(address)
}

/// The endpoint while it listens; dropping it closes every connection and
/// removes the pipe or socket.
pub struct Endpoint {
    server: Arc<sys::Server>,
    stopping: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
    open: Arc<Mutex<HashMap<u64, Closer>>>,
}

impl Endpoint {
    /// Listens at `address` and answers every connection with the tools
    /// over `readers`. Fails when another app already answers there.
    pub fn start(address: &Path, readers: Arc<dyn Readers + Send + Sync>) -> io::Result<Endpoint> {
        let server = Arc::new(sys::Server::bind(address)?);
        let stopping = Arc::new(AtomicBool::new(false));
        let open: Arc<Mutex<HashMap<u64, Closer>>> = Default::default();
        let accepting = {
            let (server, stopping, open) = (server.clone(), stopping.clone(), open.clone());
            std::thread::Builder::new().name("mcp-endpoint".into()).spawn(move || accept_all(&server, &stopping, &open, &readers))?
        };
        Ok(Endpoint { server, stopping, accepting: Some(accepting), open })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.server.wake();
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        self.server.remove();
        let open: Vec<Closer> = lock(&self.open).drain().map(|(_, close)| close).collect();
        for close in open {
            close();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes connections until the endpoint stops, each served on its own thread.
fn accept_all(server: &sys::Server, stopping: &AtomicBool, open: &Arc<Mutex<HashMap<u64, Closer>>>, readers: &Arc<dyn Readers + Send + Sync>) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let link = server.accept();
        if stopping.load(Ordering::SeqCst) {
            if let Ok(link) = link {
                (link.close)();
            }
            return;
        }
        let Ok(link) = link else {
            // A connection that failed to open; the next one may not.
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        lock(open).insert(id, link.close.clone());
        let (still_open, readers) = (open.clone(), readers.clone());
        let served = std::thread::Builder::new().name("mcp-connection".into()).spawn(move || {
            let Link { reader, writer, close } = link;
            let _ = super::serve(BufReader::new(reader), writer, &*readers);
            close();
            lock(&still_open).remove(&id);
        });
        if served.is_err() {
            if let Some(close) = lock(open).remove(&id) {
                close();
            }
        }
    }
}

impl Endpoint {
    /// How many AI clients are connected now.
    pub fn clients(&self) -> usize {
        lock(&self.open).len()
    }
}

/// The command line an AI client starts: the app at `exe`, then `--mcp`.
/// The path is quoted when it has spaces.
pub fn command_line(exe: &Path) -> String {
    let path = exe.display().to_string();
    if path.chars().any(char::is_whitespace) {
        format!("\"{path}\" --mcp")
    } else {
        format!("{path} --mcp")
    }
}

/// What the endpoint is doing, as Settings shows it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Status {
    /// The system gives no place for the endpoint: it can never listen.
    Unavailable,
    /// The switch is off: nothing listens.
    #[default]
    Off,
    /// Listening, with this many AI clients connected.
    Listening(usize),
    /// Turned on but could not start, and why.
    Failed(String),
}

/// The endpoint following the Settings switch: listening while it is on,
/// gone while it is off.
pub struct Switch {
    address: Option<PathBuf>,
    endpoint: Option<Endpoint>,
    /// Why starting failed while on; not tried again until turned off and on.
    failed: Option<String>,
}

impl Switch {
    /// Off, for the endpoint at `address` (none: it can never start).
    pub fn new(address: Option<PathBuf>) -> Self {
        Switch { address, endpoint: None, failed: None }
    }

    /// What the endpoint is doing now.
    pub fn status(&self) -> Status {
        match (&self.address, &self.endpoint, &self.failed) {
            (None, _, _) => Status::Unavailable,
            (_, Some(endpoint), _) => Status::Listening(endpoint.clients()),
            (_, None, Some(why)) => Status::Failed(why.clone()),
            (_, None, None) => Status::Off,
        }
    }

    /// Starts or stops the endpoint as `on` says; why it could not start,
    /// once, when it fails.
    pub fn follow(&mut self, on: bool, readers: impl FnOnce() -> Arc<dyn Readers + Send + Sync>) -> Option<String> {
        if !on {
            self.endpoint = None;
            self.failed = None;
            return None;
        }
        if self.endpoint.is_some() || self.failed.is_some() {
            return None;
        }
        let started = match &self.address {
            Some(address) => Endpoint::start(address, readers()),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "no folder for the endpoint")),
        };
        match started {
            Ok(endpoint) => {
                self.endpoint = Some(endpoint);
                None
            }
            Err(e) => {
                // Shown on Settings and in a notice, so in the app's language.
                let why = crate::i18n::tf("settings.general.aiClients.couldNotAnswer", &[("error", &e)]);
                self.failed = Some(why.clone());
                Some(why)
            }
        }
    }
}

/// The JSON-RPC error code the bridge answers when the app does not.
pub const NOT_ANSWERING: i64 = -32000;

/// What the bridge tells the client when the app does not answer.
fn not_answering(cause: &io::Error) -> String {
    format!(
        "Ultimate PC Manager is not answering: open the app and turn on Settings > General > AI clients > \"Answer AI clients (MCP)\" ({cause})"
    )
}

/// `--mcp`: forwards `input` to the app over `link` and the app's replies
/// to `output`, until either side ends. When the app could not be reached
/// (`link` is the error), answers the client's first request with a
/// JSON-RPC error and returns that error.
pub fn bridge(input: impl Read + Send + 'static, mut output: impl Write + Send + 'static, link: io::Result<Link>) -> io::Result<()> {
    let link = match link {
        Ok(link) => link,
        Err(e) => {
            refuse(BufReader::new(input), &mut output, &not_answering(&e))?;
            return Err(e);
        }
    };
    let Link { reader, writer, close } = link;
    let (ended, first_end) = mpsc::channel::<()>();
    let to_client = {
        let ended = ended.clone();
        std::thread::spawn(move || {
            let copied = forward(reader, &mut output);
            let _ = ended.send(());
            copied
        })
    };
    // Standard input cannot be woken, so this thread is left behind when
    // the app ends first; the process exits without it.
    std::thread::spawn(move || {
        let _ = forward(input, writer);
        let _ = ended.send(());
    });
    let _ = first_end.recv();
    close();
    to_client.join().unwrap_or(Ok(()))
}

/// Copies `from` to `to` until `from` ends, each piece flushed at once.
fn forward(mut from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut buf = [0u8; 8192];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..n])?;
        to.flush()?;
    }
}

/// Answers the first request read from `input` with the error `message`
/// (notifications get no reply), or nothing if `input` ends first.
fn refuse(input: impl BufRead, output: &mut impl Write, message: &str) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let id = match serde_json::from_str::<Value>(&line) {
            Ok(message) => match message.get("id") {
                Some(id) => id.clone(),
                // A notification: JSON-RPC never answers it.
                None if message.get("method").is_some() => continue,
                None => Value::Null,
            },
            Err(_) => Value::Null,
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "error": {"code": NOT_ANSWERING, "message": message}});
        writeln!(output, "{reply}")?;
        return output.flush();
    }
    Ok(())
}

#[cfg(test)]
mod tests;
