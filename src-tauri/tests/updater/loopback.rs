use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(5);

#[derive(Clone)]
pub struct Reply {
    head: String,
    body: Vec<u8>,
    pause_per_byte: Option<Duration>,
    stays_open: bool,
}

impl Reply {
    fn new(head: String, body: Vec<u8>) -> Self {
        Self {
            head,
            body,
            pause_per_byte: None,
            stays_open: false,
        }
    }

    fn announcing(length: u64, body: Vec<u8>) -> Self {
        Self::new(
            format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {length}\r\n\r\n"),
            body,
        )
    }

    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        Self::announcing(body.len() as u64, body)
    }

    pub fn ok_without_length(body: impl Into<Vec<u8>>) -> Self {
        Self::new(
            "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_owned(),
            body.into(),
        )
    }

    pub fn status(line: &str) -> Self {
        Self::new(
            format!("HTTP/1.1 {line}\r\nconnection: close\r\ncontent-length: 0\r\n\r\n"),
            Vec::new(),
        )
    }

    pub fn redirect(to: &str) -> Self {
        Self::new(
            format!(
                "HTTP/1.1 302 Found\r\nconnection: close\r\nlocation: {to}\r\ncontent-length: 0\r\n\r\n"
            ),
            Vec::new(),
        )
    }

    pub fn silent() -> Self {
        Self {
            stays_open: true,
            ..Self::new(String::new(), Vec::new())
        }
    }

    pub fn broken_off(length: u64, sent: impl Into<Vec<u8>>) -> Self {
        Self::announcing(length, sent.into())
    }

    pub fn stalled(length: u64, sent: impl Into<Vec<u8>>) -> Self {
        Self {
            stays_open: true,
            ..Self::announcing(length, sent.into())
        }
    }

    pub fn dripping(body: impl Into<Vec<u8>>, pause: Duration) -> Self {
        Self {
            pause_per_byte: Some(pause),
            ..Self::ok(body)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenRequest {
    pub line: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Default)]
struct Seen {
    replies: Mutex<HashMap<String, Reply>>,
    requests: Mutex<Vec<SeenRequest>>,
    closed: Mutex<Vec<(String, Instant)>>,
    connections: AtomicUsize,
}

pub struct Loopback {
    address: SocketAddr,
    seen: Arc<Seen>,
}

impl Loopback {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(Seen::default());
        let shared = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let shared = Arc::clone(&shared);
                shared.connections.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || serve(&shared, stream.unwrap()));
            }
        });
        Self { address, seen }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub fn answer(&self, path: &str, reply: Reply) {
        self.seen
            .replies
            .lock()
            .unwrap()
            .insert(path.to_owned(), reply);
    }

    pub fn requests(&self) -> Vec<SeenRequest> {
        self.seen.requests.lock().unwrap().clone()
    }

    pub fn count(&self, path: &str) -> usize {
        let line = format!("GET {path} HTTP/1.1");
        self.requests().iter().filter(|r| r.line == line).count()
    }

    pub fn connections(&self) -> usize {
        self.seen.connections.load(Ordering::SeqCst)
    }

    pub fn closed_at(&self, path: &str, limit: Duration) -> Instant {
        let deadline = Instant::now() + limit;
        loop {
            let closed = self.seen.closed.lock().unwrap().clone();
            if let Some((_, at)) = closed.iter().rev().find(|(seen, _)| seen == path) {
                return *at;
            }
            assert!(Instant::now() < deadline, "{path} was not closed");
            std::thread::sleep(POLL);
        }
    }
}

fn read_request(stream: &TcpStream) -> Option<SeenRequest> {
    let mut lines = BufReader::new(stream).lines();
    let line = lines.next()?.ok()?;
    let mut headers: Vec<(String, String)> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            line.split_once(": ")
                .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
        })
        .collect();
    headers.sort();
    Some(SeenRequest { line, headers })
}

fn send_body(stream: &mut TcpStream, reply: &Reply) -> std::io::Result<()> {
    let Some(pause) = reply.pause_per_byte else {
        return stream.write_all(&reply.body);
    };
    for byte in &reply.body {
        stream.write_all(&[*byte])?;
        std::thread::sleep(pause);
    }
    Ok(())
}

fn serve(seen: &Seen, mut stream: TcpStream) {
    let Some(request) = read_request(&stream) else {
        return;
    };
    let path = request.line.split(' ').nth(1).unwrap().to_owned();
    seen.requests.lock().unwrap().push(request);
    let reply = seen.replies.lock().unwrap().get(&path).cloned();
    let reply = reply.unwrap_or_else(|| Reply::status("404 Not Found"));
    let sent = stream
        .write_all(reply.head.as_bytes())
        .and_then(|()| send_body(&mut stream, &reply));
    if sent.is_ok() && reply.stays_open {
        while matches!(stream.read(&mut [0; 64]), Ok(read) if read > 0) {}
    }
    if sent.is_err() || reply.stays_open {
        seen.closed.lock().unwrap().push((path, Instant::now()));
    }
}
