//! Framed packet reader and writer over a `TcpStream` or a local channel (compression, optional
//! AES/CFB8).

use ferrocraft_protocol::frame::{FrameDecoder, FrameEncoder};
use ferrocraft_protocol::{Error, PacketSet};
use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, Sender};

pub struct Reader {
    stream: Box<dyn Read + Send>,
    decoder: FrameDecoder,
}

impl Reader {
    pub fn new(stream: impl Read + Send + 'static) -> Reader {
        Reader {
            stream: Box::new(stream),
            decoder: FrameDecoder::default(),
        }
    }

    pub fn set_compression(&mut self, threshold: i32) {
        self.decoder.set_compression(threshold);
    }

    /// Decrypts all bytes read from now on.
    pub fn enable_encryption(&mut self, secret: &[u8; 16]) {
        self.decoder.enable_encryption(secret);
    }

    /// Next packet; an id that `P` does not know is an error.
    pub fn recv<P: PacketSet>(&mut self) -> io::Result<P> {
        let frame = self.frame()?;
        P::decode(&frame).map_err(to_io)
    }

    /// Like `recv`, but a packet id missing from `P` gives `None`.
    pub fn recv_or_skip<P: PacketSet>(&mut self) -> io::Result<Option<P>> {
        let frame = self.frame()?;
        match P::decode(&frame) {
            Ok(p) => Ok(Some(p)),
            Err(Error::UnknownPacket(_)) => Ok(None),
            Err(e) => Err(to_io(e)),
        }
    }

    fn frame(&mut self) -> io::Result<Vec<u8>> {
        let mut buf = [0u8; 16384];
        loop {
            if let Some(f) = self.decoder.next_frame().map_err(to_io)? {
                return Ok(f);
            }
            let n = self.stream.read(&mut buf)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.decoder.feed(&buf[..n]);
        }
    }
}

pub struct Writer {
    stream: Box<dyn Write + Send>,
    encoder: FrameEncoder,
}

impl Writer {
    pub fn new(stream: impl Write + Send + 'static) -> Writer {
        Writer {
            stream: Box::new(stream),
            encoder: FrameEncoder::default(),
        }
    }

    pub fn set_compression(&mut self, threshold: i32) {
        self.encoder.set_compression(threshold);
    }

    /// Encrypts everything sent from now on.
    pub fn enable_encryption(&mut self, secret: &[u8; 16]) {
        self.encoder.enable_encryption(secret);
    }

    pub fn send<P: PacketSet>(&mut self, packet: &P) -> io::Result<()> {
        let mut out = Vec::new();
        self.encoder
            .encode(&packet.encode(), &mut out)
            .map_err(to_io)?;
        self.stream.write_all(&out)
    }
}

fn to_io(e: Error) -> io::Error {
    match e {
        Error::Io(e) => e,
        e => io::Error::new(io::ErrorKind::InvalidData, e.to_string()),
    }
}

/// The reading end of a local channel: one message per frame, an empty message or a dropped
/// sender is the end of the stream.
pub struct ChannelRead {
    rx: Receiver<Vec<u8>>,
    buf: Vec<u8>,
    at: usize,
}

impl ChannelRead {
    pub fn new(rx: Receiver<Vec<u8>>) -> Self {
        Self {
            rx,
            buf: Vec::new(),
            at: 0,
        }
    }
}

impl Read for ChannelRead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at == self.buf.len() {
            match self.rx.recv() {
                Ok(m) if !m.is_empty() => (self.buf, self.at) = (m, 0),
                _ => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// The writing end of a local channel.
pub struct ChannelWrite(pub Sender<Vec<u8>>);

impl Write for ChannelWrite {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.0
            .send(buf.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
