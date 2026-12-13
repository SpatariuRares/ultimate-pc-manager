//! Tests for `crate::mcp::endpoint`.

use super::*;
use crate::mcp::tests::{code, readers, Fixed};

/// A unique address for one test, removed when dropped.
struct TestAddress(PathBuf);

impl TestAddress {
    fn new() -> Self {
        TestAddress(sys::test_address())
    }
}

impl Drop for TestAddress {
    fn drop(&mut self) {
        sys::forget_test_address(&self.0);
    }
}

/// What the client reads, shared with the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn replies(&self) -> Vec<Value> {
        String::from_utf8(lock(&self.0).clone()).unwrap().lines().map(|l| serde_json::from_str(l).expect("one JSON reply per line")).collect()
    }
}

/// The client's messages, one per line, then the end of its input.
fn client(messages: &[Value]) -> io::Cursor<Vec<u8>> {
    io::Cursor::new(messages.iter().map(|m| format!("{m}\n")).collect::<String>().into_bytes())
}

fn named_pc() -> Arc<dyn Readers + Send + Sync> {
    Arc::new(Fixed { facts: vec![("Computer name", "test-pc".into())], ..readers() })
}

fn summary_call(id: i64) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "system_summary"}})
}

#[test]
fn an_ai_client_reads_the_system_summary_through_the_bridge_which_ends_with_its_input() {
    let address = TestAddress::new();
    let _endpoint = Endpoint::start(&address.0, named_pc()).expect("listening");
    let output = Shared::default();
    // Like a real client, it sends each request once the one before is
    // answered and closes its input once every answer has come.
    let input = Scripted {
        lines: vec![
            (json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), 0),
            (json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), 1),
            (summary_call(2), 1),
        ]
        .into(),
        pending: Vec::new(),
        answered_at_end: 2,
        output: output.clone(),
    };
    let (done, finished) = mpsc::channel();
    let (out, addr) = (output.clone(), address.0.clone());
    std::thread::spawn(move || done.send(bridge(input, out, connect(&addr))));
    let ended = finished.recv_timeout(std::time::Duration::from_secs(10)).expect("the bridge ends when its input ends");
    assert!(ended.is_ok(), "{ended:?}");
    let replies = output.replies();
    assert_eq!(replies.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), [json!(1), json!(2)], "{replies:?}");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "ultimate-pc-manager");
    assert_eq!(replies[1]["result"]["structuredContent"]["system"]["computer_name"], "test-pc", "{}", replies[1]);
}

/// A client's input: each line once `output` holds the replies it
/// waits for, then the end once it holds `answered_at_end`.
struct Scripted {
    lines: std::collections::VecDeque<(Value, usize)>,
    pending: Vec<u8>,
    answered_at_end: usize,
    output: Shared,
}

impl Scripted {
    fn wait_for(&self, replies: usize) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while lock(&self.output.0).iter().filter(|b| **b == b'\n').count() < replies && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            match self.lines.pop_front() {
                Some((line, after)) => {
                    self.wait_for(after);
                    self.pending = format!("{line}\n").into_bytes();
                }
                None => {
                    self.wait_for(self.answered_at_end);
                    return Ok(0);
                }
            }
        }
        let n = buf.len().min(self.pending.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

#[test]
fn with_the_endpoint_stopped_the_bridge_answers_a_json_rpc_error_and_ends() {
    let address = TestAddress::new();
    drop(Endpoint::start(&address.0, named_pc()).expect("listening"));
    assert!(connect(&address.0).is_err(), "nothing answers once stopped");
    let output = Shared::default();
    let input = client(&[json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), summary_call(7), summary_call(8)]);
    let ended = bridge(input, output.clone(), connect(&address.0));
    assert!(ended.is_err(), "the bridge reports it could not connect");
    let replies = output.replies();
    assert_eq!(replies.len(), 1, "one error, then the bridge ends: {replies:?}");
    assert_eq!((replies[0]["id"].clone(), code(&replies[0])), (json!(7), NOT_ANSWERING));
    let message = replies[0]["error"]["message"].as_str().unwrap();
    assert!(message.contains("not answering") && message.contains("Answer AI clients (MCP)"), "{message}");
}

#[test]
fn the_bridge_ends_when_the_app_closes_the_connection() {
    let address = TestAddress::new();
    let endpoint = Endpoint::start(&address.0, named_pc()).expect("listening");
    let link = connect(&address.0);
    // A client that never closes its input.
    let (keep_open, never) = mpsc::channel::<()>();
    struct Open(mpsc::Receiver<()>);
    impl Read for Open {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || done.send(bridge(Open(never), Shared::default(), link)));
    std::thread::sleep(std::time::Duration::from_millis(100));
    drop(endpoint);
    let ended = finished.recv_timeout(std::time::Duration::from_secs(10)).expect("the bridge ends when the app closes");
    assert!(ended.is_ok(), "{ended:?}");
    drop(keep_open);
}

#[test]
fn one_endpoint_answers_at_an_address() {
    let address = TestAddress::new();
    let _first = Endpoint::start(&address.0, named_pc()).expect("listening");
    assert!(Endpoint::start(&address.0, named_pc()).is_err(), "a second app does not take over the first's endpoint");
    assert!(connect(&address.0).is_ok(), "the first still answers");
}

#[test]
fn the_switch_listens_only_while_on() {
    let address = TestAddress::new();
    let mut switch = Switch::new(Some(address.0.clone()));
    assert_eq!(switch.follow(false, named_pc), None);
    assert!(connect(&address.0).is_err(), "off: nothing listens");
    assert_eq!(switch.follow(true, named_pc), None);
    assert!(connect(&address.0).is_ok(), "on: the endpoint answers");
    assert_eq!(switch.follow(true, || panic!("already listening, not started again")), None);
    switch.follow(false, named_pc);
    assert!(connect(&address.0).is_err(), "off again: nothing listens");
}

/// The switch's status once it settles, waiting up to two seconds for
/// a connection to be taken or to end.
fn settled(switch: &Switch, want: &Status) -> Status {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let now = switch.status();
        if &now == want || std::time::Instant::now() > until {
            return now;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_status_counts_the_ai_clients_connected_while_on() {
    let address = TestAddress::new();
    let mut switch = Switch::new(Some(address.0.clone()));
    assert_eq!(switch.status(), Status::Off);
    switch.follow(true, named_pc);
    assert_eq!(switch.status(), Status::Listening(0));
    let first = connect(&address.0).expect("on");
    let second = connect(&address.0).expect("on");
    assert_eq!(settled(&switch, &Status::Listening(2)), Status::Listening(2));
    (first.close)();
    drop(first);
    assert_eq!(settled(&switch, &Status::Listening(1)), Status::Listening(1), "a client that left is not counted");
    drop(second);
    switch.follow(false, named_pc);
    assert_eq!(switch.status(), Status::Off);
}

#[test]
fn the_status_says_why_the_endpoint_could_not_start_until_turned_off() {
    let address = TestAddress::new();
    let _other_app = Endpoint::start(&address.0, named_pc()).expect("listening");
    let mut switch = Switch::new(Some(address.0.clone()));
    let said = switch.follow(true, named_pc).expect("could not start");
    assert_eq!(switch.status(), Status::Failed(said));
    switch.follow(false, named_pc);
    assert_eq!(switch.status(), Status::Off);
}

#[test]
fn without_a_place_for_the_endpoint_the_status_is_unavailable() {
    let mut switch = Switch::new(None);
    assert_eq!(switch.status(), Status::Unavailable);
    switch.follow(true, named_pc);
    assert_eq!(switch.status(), Status::Unavailable);
}

#[test]
fn the_command_line_is_the_apps_path_then_mcp_quoted_when_it_has_spaces() {
    assert_eq!(command_line(Path::new("/opt/upm/ultimate-pc-manager")), "/opt/upm/ultimate-pc-manager --mcp");
    assert_eq!(
        command_line(Path::new(r"C:\Program Files\Ultimate PC Manager\ultimate-pc-manager.exe")),
        r#""C:\Program Files\Ultimate PC Manager\ultimate-pc-manager.exe" --mcp"#
    );
}

#[test]
fn a_switch_that_cannot_listen_says_why_once() {
    let mut switch = Switch::new(None);
    assert!(switch.follow(true, named_pc).is_some_and(|m| m.contains("AI clients (MCP)")));
    assert_eq!(switch.follow(true, named_pc), None, "said once, not every frame");
}

#[cfg(unix)]
#[test]
fn with_the_endpoint_stopped_no_socket_file_is_left() {
    let address = TestAddress::new();
    let endpoint = Endpoint::start(&address.0, named_pc()).expect("listening");
    assert!(address.0.exists());
    drop(endpoint);
    assert!(!address.0.exists(), "{:?} removed", address.0);
}

#[test]
fn the_endpoint_stops_promptly_even_once_its_address_is_gone() {
    let address = TestAddress::new();
    let endpoint = Endpoint::start(&address.0, named_pc()).expect("listening");
    let client = connect(&address.0).expect("on");
    // The folder emptied under the app (log out, a cleaner, a test's
    // own clean up): stopping must not depend on reaching the address.
    sys::forget_test_address(&address.0);
    let (stopped, done) = mpsc::channel();
    std::thread::spawn(move || {
        drop(endpoint);
        let _ = stopped.send(());
    });
    done.recv_timeout(std::time::Duration::from_secs(5)).expect("the endpoint stops");
    let mut reader = client.reader;
    assert_eq!(reader.read(&mut [0u8; 16]).ok(), Some(0), "the client's connection is closed");
}

#[cfg(unix)]
#[test]
fn only_the_current_user_can_reach_the_socket() {
    use std::os::unix::fs::PermissionsExt;
    let address = TestAddress::new();
    let _endpoint = Endpoint::start(&address.0, named_pc()).expect("listening");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&address.0), 0o600, "the socket: owner only");
    assert_eq!(mode(address.0.parent().unwrap()), 0o700, "its folder: owner only");
}

#[cfg(unix)]
#[test]
fn a_socket_left_by_an_app_that_did_not_stop_is_replaced() {
    let address = TestAddress::new();
    std::fs::create_dir_all(address.0.parent().unwrap()).unwrap();
    drop(std::os::unix::net::UnixListener::bind(&address.0).expect("a stale socket"));
    assert!(address.0.exists());
    let _endpoint = Endpoint::start(&address.0, named_pc()).expect("listening over the stale socket");
    assert!(connect(&address.0).is_ok());
}
