use std::io::{self, BufRead, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Write one NDJSON message and flush it.
pub fn write_message<T: Serialize, W: Write>(writer: &mut W, message: &T) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Read one NDJSON message. `Ok(None)` is a clean end of stream.
///
/// A line that is empty or malformed returns an error rather than silently
/// skipping input: a control client that sends the wrong framing should get a
/// visible refusal.
pub fn read_message<T: DeserializeOwned, R: BufRead>(reader: &mut R) -> io::Result<Option<T>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let line = line.trim();
    if line.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty IPC message",
        ));
    }
    serde_json::from_str(line)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use shell_domain::ThemePreference;
    use std::io::Cursor;

    #[test]
    fn requests_round_trip_as_one_line_each() {
        let requests = [
            Request::ThemeSet {
                mode: ThemePreference::Dark,
            },
            Request::ThemeGet,
            Request::Status,
            Request::SettingsOpen,
            Request::Refresh,
            Request::Quit,
            Request::Ping,
        ];
        let mut wire = Vec::new();
        for request in &requests {
            write_message(&mut wire, request).expect("encode");
        }
        assert_eq!(
            wire.iter().filter(|byte| **byte == b'\n').count(),
            requests.len()
        );
        let mut reader = Cursor::new(wire);
        for expected in &requests {
            assert_eq!(
                read_message(&mut reader).expect("decode"),
                Some(expected.clone())
            );
        }
        assert_eq!(read_message::<Request, _>(&mut reader).expect("eof"), None);
    }

    #[test]
    fn malformed_and_empty_lines_are_errors() {
        let mut bad = Cursor::new(b"{\"op\":\"nope\"}\n".to_vec());
        assert!(read_message::<Request, _>(&mut bad).is_err());
        let mut empty = Cursor::new(b"\n".to_vec());
        assert!(read_message::<Request, _>(&mut empty).is_err());
    }
}
