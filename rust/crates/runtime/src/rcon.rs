//! A single outstanding request per loopback connection. A framing error,
//! disconnect or timeout discards the connection before the next operation.
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    time::{Duration, Instant},
};

const MAX_FRAME: usize = 4096;
pub(crate) struct Console {
    stream: TcpStream,
    next: i32,
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
}

impl Console {
    pub fn connect(port: u16, password: &str, deadline: Instant) -> io::Result<Self> {
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let stream = TcpStream::connect_timeout(&addr.into(), remaining(deadline)?)?;
        let mut conn = Self { stream, next: 0 };
        conn.send(3, password, deadline)?;
        conn.reply(2, deadline)?;
        Ok(conn)
    }

    pub fn query(&mut self, command: &str, deadline: Instant) -> io::Result<String> {
        self.send(2, command, deadline)?;
        self.reply(0, deadline)
    }

    pub fn quit(&mut self, deadline: Instant) -> io::Result<()> {
        self.send(2, "/quit", deadline)
    }

    fn send(&mut self, kind: i32, text: &str, deadline: Instant) -> io::Result<()> {
        if text.len() > MAX_FRAME - 10 || text.contains(['\0', '\r', '\n']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid command",
            ));
        }
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| io::Error::other("request ID exhausted"))?;
        let mut bytes = Vec::new();
        for field in [text.len() as i32 + 10, self.next, kind] {
            bytes.extend(field.to_le_bytes());
        }
        bytes.extend(text.as_bytes());
        bytes.extend([0, 0]);
        self.stream.set_write_timeout(Some(remaining(deadline)?))?;
        self.stream.write_all(&bytes)
    }

    fn read(&mut self, mut buf: &mut [u8], deadline: Instant) -> io::Result<()> {
        while !buf.is_empty() {
            self.stream.set_read_timeout(Some(remaining(deadline)?))?;
            let n = self.stream.read(buf)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf = &mut buf[n..];
        }
        Ok(())
    }

    fn reply(&mut self, expected: i32, deadline: Instant) -> io::Result<String> {
        for _ in 0..8 {
            let mut size = [0; 4];
            self.read(&mut size, deadline)?;
            let n = u32::from_le_bytes(size) as usize;
            if !(10..=MAX_FRAME).contains(&n) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut frame = vec![0; n];
            self.read(&mut frame, deadline)?;
            let id = i32::from_le_bytes(frame[..4].try_into().unwrap());
            let kind = i32::from_le_bytes(frame[4..8].try_into().unwrap());
            if frame[n - 2..] != [0, 0] || frame[8..n - 2].contains(&0) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if id == -1 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if id == self.next && kind == expected {
                return String::from_utf8(frame[8..n - 2].to_vec())
                    .map_err(|_| io::ErrorKind::InvalidData.into());
            }
        }
        Err(io::Error::other("unmatched RCON replies"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    fn mock(response: Vec<u8>) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        (
            port,
            thread::spawn(move || {
                let (mut conn, _) = listener.accept().unwrap();
                conn.read_exact(&mut [0; 18]).unwrap();
                conn.write_all(&response).unwrap();
            }),
        )
    }

    #[test]
    fn rejects_bad_credentials_unmatched_ids_and_malformed_frames() {
        let denial = vec![10, 0, 0, 0, 255, 255, 255, 255, 2, 0, 0, 0, 0, 0];
        let mut mismatch = denial.clone();
        mismatch[4..8].copy_from_slice(&42_i32.to_le_bytes());
        let mut malformed = denial.clone();
        malformed[13] = 7;
        for data in [denial, mismatch, malformed, vec![255; 4], vec![1; 4]] {
            let (port, t) = mock(data);
            assert!(
                Console::connect(port, "test", Instant::now() + Duration::from_secs(2)).is_err()
            );
            t.join().unwrap();
        }
    }
}
