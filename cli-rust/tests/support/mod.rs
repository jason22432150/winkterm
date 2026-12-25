use std::{
    io::{BufRead, BufReader},
    net::TcpStream,
    time::Duration,
};

pub fn read_request(stream: &mut TcpStream) -> String {
    // The test listener polls nonblocking, but BSD/Darwin can inherit its
    // flags on the accepted socket. Blocking BufRead needs explicit
    // normalization; SO_RCVTIMEO alone does not override O_NONBLOCK.
    stream.set_nonblocking(false).unwrap();
    let timeout = Some(Duration::from_secs(2));
    stream.set_read_timeout(timeout).unwrap();
    stream.set_write_timeout(timeout).unwrap();
    let mut request = String::new();
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
        request.push_str(&line);
    }
    request.to_ascii_lowercase()
}
