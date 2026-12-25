use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

/// A request as the platform heard it.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub content_type: Option<String>,
    pub range: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct Reply {
    status: u16,
    body: String,
    headers: Vec<Header>,
}

#[derive(Debug, Clone)]
struct Header {
    name: String,
    value: String,
}

impl Reply {
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_string(),
            headers: Vec::new(),
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push(Header {
            name: name.to_string(),
            value: value.to_string(),
        });
        self
    }
}

/// A platform on this machine's loopback that answers each request as the test says.
pub struct StandIn {
    address: String,
    heard: Arc<Mutex<Vec<Request>>>,
}

impl StandIn {
    pub fn answering(answer: impl Fn(&Request) -> Reply + Send + 'static) -> Self {
        Self::listening(move |stream, heard| serve(stream, &answer, heard))
    }

    /// A service that takes each connection and closes it before answering.
    pub fn hanging_up() -> Self {
        Self::listening(|stream, _| drop(stream))
    }

    fn listening(handle: impl Fn(TcpStream, &Mutex<Vec<Request>>) + Send + 'static) -> Self {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(error) => panic!("no loopback port: {error}"),
        };
        let address = match listener.local_addr() {
            Ok(local) => format!("http://{local}"),
            Err(error) => panic!("no loopback address: {error}"),
        };
        let heard = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&heard);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                handle(stream, &log);
            }
        });
        Self { address, heard }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn heard(&self) -> Vec<Request> {
        match self.heard.lock() {
            Ok(heard) => heard.clone(),
            Err(poisoned) => panic!("the stand-in's log is poisoned: {poisoned}"),
        }
    }
}

fn serve(stream: TcpStream, answer: &impl Fn(&Request) -> Reply, log: &Mutex<Vec<Request>>) {
    let Ok(reading) = stream.try_clone() else {
        return;
    };
    let Some(request) = read_request(&mut BufReader::new(reading)) else {
        return;
    };
    let reply = answer(&request);
    if let Ok(mut heard) = log.lock() {
        heard.push(request);
    }
    let mut head = format!(
        "HTTP/1.1 {} Stand-in\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reply.body.len()
    );
    for header in &reply.headers {
        head.push_str(&header.name);
        head.push_str(": ");
        head.push_str(&header.value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let mut writing = stream;
    let _ = writing
        .write_all(head.as_bytes())
        .and_then(|()| writing.write_all(reply.body.as_bytes()));
}

/// A chunked body read to its last chunk, so no byte of the request is left unread when the stand-in closes.
fn read_chunks(reader: &mut BufReader<TcpStream>) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        reader.read_line(&mut size).ok()?;
        let size = usize::from_str_radix(size.trim_end().split(';').next()?, 16).ok()?;
        let mut chunk = vec![0; size + 2];
        reader.read_exact(&mut chunk).ok()?;
        if size == 0 {
            return Some(body);
        }
        body.extend(chunk.get(..size)?);
    }
}

fn read_request(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let method = words.next()?.to_string();
    let path = words.next()?.to_string();

    let mut authorization = None;
    let mut content_type = None;
    let mut range = None;
    let mut length = 0;
    let mut chunked = false;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("authorization") {
            authorization = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("content-type") {
            content_type = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("range") {
            range = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().ok()?;
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        }
    }

    let body = if chunked {
        read_chunks(reader)?
    } else {
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        body
    };
    Some(Request {
        method,
        path,
        authorization,
        content_type,
        range,
        body: String::from_utf8(body).ok()?,
    })
}
