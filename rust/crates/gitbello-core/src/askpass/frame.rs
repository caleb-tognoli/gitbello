//! The wire format between `gitbello-askpass` and the prompt broker
//! (docs/ASKPASS.md). std only: the helper includes this file with
//! `#[path]`, so it must not name anything else in the crate.
//!
//! A request is four fields, a reply a status byte and one field; a field
//! is its length as a little-endian `u32`, then its bytes.

use std::io::{self, Read, Write};

/// The first field of every request; a helper from another build is refused.
pub const VERSION: &str = "gitbello-askpass 1";

/// The broker's address (`127.0.0.1:<port>`).
pub const ENV_ADDR: &str = "GITBELLO_ASKPASS_ADDR";
/// The broker's token for this app run (32 hex digits).
pub const ENV_TOKEN: &str = "GITBELLO_ASKPASS_TOKEN";
/// `<scope>.<process>`: which run and which git process asks.
pub const ENV_RUN: &str = "GITBELLO_ASKPASS_RUN";

/// The longest field either side accepts.
pub const MAX_FIELD: usize = 64 * 1024;

const ANSWER: u8 = 0;
const CANCEL: u8 = 1;

/// What the helper sends: who it is and what git or ssh asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub token: String,
    pub run: String,
    pub prompt: String,
}

/// What the broker answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Answer(Vec<u8>),
    Cancel,
}

impl Request {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut buf = Vec::new();
        for field in [
            VERSION.as_bytes(),
            self.token.as_bytes(),
            self.run.as_bytes(),
            self.prompt.as_bytes(),
        ] {
            put_field(&mut buf, field)?;
        }
        out.write_all(&buf)?;
        out.flush()
    }

    /// Reads a request; a wrong version, a field past [`MAX_FIELD`] or
    /// a token or run that is not UTF-8 is an `InvalidData` error.
    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        if read_field(input)? != VERSION.as_bytes() {
            return Err(invalid("unknown helper version"));
        }
        let token = String::from_utf8(read_field(input)?).map_err(|_| invalid("token"))?;
        let run = String::from_utf8(read_field(input)?).map_err(|_| invalid("run"))?;
        let prompt = String::from_utf8_lossy(&read_field(input)?).into_owned();
        Ok(Self { token, run, prompt })
    }
}

impl Reply {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut buf = Vec::new();
        match self {
            Self::Answer(answer) => {
                buf.push(ANSWER);
                put_field(&mut buf, answer)?;
            }
            Self::Cancel => {
                buf.push(CANCEL);
                put_field(&mut buf, b"")?;
            }
        }
        out.write_all(&buf)?;
        out.flush()
    }

    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        let mut status = [0u8; 1];
        input.read_exact(&mut status)?;
        let field = read_field(input)?;
        match status[0] {
            ANSWER => Ok(Self::Answer(field)),
            CANCEL => Ok(Self::Cancel),
            _ => Err(invalid("unknown reply")),
        }
    }
}

pub fn put_field(buf: &mut Vec<u8>, field: &[u8]) -> io::Result<()> {
    if field.len() > MAX_FIELD {
        return Err(invalid("field too long"));
    }
    let len = u32::try_from(field.len()).map_err(|_| invalid("field too long"))?;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(field);
    Ok(())
}

pub fn read_field(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    input.read_exact(&mut len)?;
    let len = usize::try_from(u32::from_le_bytes(len)).map_err(|_| invalid("field length"))?;
    if len > MAX_FIELD {
        return Err(invalid("field too long"));
    }
    let mut field = vec![0u8; len];
    input.read_exact(&mut field)?;
    Ok(field)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            token: "0123456789abcdef0123456789abcdef".into(),
            run: "7.3".into(),
            prompt: "Password for 'https://ädä@example.com': ".into(),
        }
    }

    #[test]
    fn requests_and_replies_round_trip() {
        let mut buf = Vec::new();
        request().write(&mut buf).unwrap();
        assert_eq!(Request::read(&mut buf.as_slice()).unwrap(), request());

        for reply in [Reply::Answer(b"s3cr\xc3\xa9t".to_vec()), Reply::Cancel] {
            let mut buf = Vec::new();
            reply.write(&mut buf).unwrap();
            assert_eq!(Reply::read(&mut buf.as_slice()).unwrap(), reply);
        }
    }

    #[test]
    fn malformed_input_is_refused() {
        let mut good = Vec::new();
        request().write(&mut good).unwrap();

        // Cut anywhere: not enough bytes.
        for cut in [0, 3, 10, good.len() - 1] {
            let err = Request::read(&mut &good[..cut]).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof, "cut at {cut}");
        }
        // Another version.
        let mut other = Vec::new();
        put_field(&mut other, b"gitbello-askpass 0").unwrap();
        other.extend_from_slice(&good[4 + VERSION.len()..]);
        assert_eq!(
            Request::read(&mut other.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        // A length past the cap is refused before anything is allocated.
        let mut huge = (u32::MAX).to_le_bytes().to_vec();
        huge.extend_from_slice(b"x");
        assert_eq!(
            read_field(&mut huge.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(put_field(&mut Vec::new(), &vec![0; MAX_FIELD + 1]).is_err());
        // An unknown reply status.
        assert!(Reply::read(&mut [9u8, 0, 0, 0, 0].as_slice()).is_err());
    }
}
