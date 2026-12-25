//! The few parts of HTTP/1.1 the agents need, over the standard library: one request per connection, a body of known
//! length or in chunks, both bounded. It only ever listens on loopback (server.rs).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const MAX_HEAD: u64 = 64 * 1024;
/// A PostToolUse hook carries what the tool returned.
const MAX_BODY: usize = 32 * 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The value of a header, by its lowercase name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn bearer(&self) -> Option<&str> {
        self.header("authorization")?.strip_prefix("Bearer ")
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn read_request(stream: &TcpStream) -> io::Result<Request> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    read_from(&mut BufReader::new(stream), &mut { stream })
}

fn read_from(reader: &mut impl BufRead, writer: &mut impl Write) -> io::Result<Request> {
    let mut head = Vec::new();
    let mut limited = reader.by_ref().take(MAX_HEAD);
    while !head.ends_with(b"\r\n\r\n") {
        if limited.read_until(b'\n', &mut head)? == 0 {
            return Err(invalid("incomplete request head"));
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    parsed.parse(&head).map_err(|error| invalid(&error.to_string()))?;
    let mut request = Request { method: parsed.method.unwrap_or_default().to_owned(), path: parsed.path.unwrap_or_default().to_owned(), ..Request::default() };
    for header in parsed.headers.iter() {
        request.headers.push((header.name.to_ascii_lowercase(), String::from_utf8_lossy(header.value).trim().to_owned()));
    }
    if request.header("expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")) {
        writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    request.body = match request.header("transfer-encoding") {
        Some(encoding) if encoding.eq_ignore_ascii_case("chunked") => read_chunks(reader)?,
        Some(_) => return Err(invalid("unknown transfer encoding")),
        None => {
            let length = request.header("content-length").map_or(Ok(0), str::parse::<usize>).map_err(|_| invalid("bad content length"))?;
            let mut body = Vec::new();
            read_exactly(reader, length, &mut body)?;
            body
        }
    };
    Ok(request)
}

/// Appends `length` bytes to `body`, refusing past `MAX_BODY` before it allocates.
fn read_exactly(reader: &mut impl Read, length: usize, body: &mut Vec<u8>) -> io::Result<()> {
    if length > MAX_BODY - body.len().min(MAX_BODY) {
        return Err(invalid("body too large"));
    }
    match reader.take(length as u64).read_to_end(body)? {
        read if read == length => Ok(()),
        _ => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

fn read_chunks(reader: &mut impl BufRead) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line = read_line(reader)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| invalid("bad chunk size"))?;
        if size == 0 {
            // Trailers, then an empty line.
            while !read_line(reader)?.is_empty() {}
            return Ok(body);
        }
        read_exactly(reader, size, &mut body)?;
        if !read_line(reader)?.is_empty() {
            return Err(invalid("bad chunk end"));
        }
    }
}

fn read_line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    reader.by_ref().take(4096).read_line(&mut line)?;
    match line.strip_suffix('\n') {
        Some(line) => Ok(line.trim_end_matches('\r').to_owned()),
        None => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

pub fn respond(mut stream: &TcpStream, status: u16, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Service Unavailable",
    };
    let mut response = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    response.extend_from_slice(body);
    stream.write_all(&response)
}

/// Whether the other side closed a connection whose request was read whole.
pub fn is_closed(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let closed = match stream.peek(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() != io::ErrorKind::WouldBlock,
    };
    stream.set_nonblocking(false).is_err() || closed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> io::Result<Request> {
        read_from(&mut text.as_bytes(), &mut Vec::new())
    }

    #[test]
    fn a_body_of_known_length() {
        let request = read("POST /mcp HTTP/1.1\r\nAuthorization: Bearer abc\r\nContent-Length: 2\r\n\r\n{}more").unwrap();
        assert_eq!((request.method.as_str(), request.path.as_str(), request.body.as_slice()), ("POST", "/mcp", b"{}".as_slice()));
        assert_eq!(request.bearer(), Some("abc"));
    }

    #[test]
    fn a_body_in_chunks() {
        let request = read("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(request.body, b"abcde");
    }

    #[test]
    fn broken_and_oversized_requests_fail() {
        for text in [
            "POST / HTTP/1.1\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nabc",
            "POST / HTTP/1.1\r\nContent-Length: 99999999999\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nfffffffffffffff0\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_client_that_waits_is_told_to_go_on() {
        let mut out = Vec::new();
        read_from(&mut "POST / HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 1\r\n\r\nx".as_bytes(), &mut out).unwrap();
        assert!(out.starts_with(b"HTTP/1.1 100"));
    }
}
