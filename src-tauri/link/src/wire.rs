//! Frames and the encrypted stream. Every Noise message goes as `u16 BE length ‖ bytes`; after
//! the handshake the transport is a byte stream of application messages, each `u32 BE length ‖
//! JSON`, cut into Noise messages of at most `MAX_PLAIN` bytes. The two halves of a connection
//! (`Sender`, `Receiver`) keep their own nonces, so one thread may write while another reads.

use crate::{LinkError, Result};
use snow::StatelessTransportState;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

/// The largest Noise message.
pub const MAX_FRAME: usize = 65535;
/// The most plaintext one Noise message carries (its tag takes 16 bytes).
pub const MAX_PLAIN: usize = MAX_FRAME - 16;
/// The largest application message.
pub const MAX_MESSAGE: usize = 8 * 1024 * 1024;
/// Every so many Noise messages each direction's key is replaced (`rekey_outgoing`/`_incoming`).
pub const REKEY_EVERY: u64 = 10_000;

pub fn write_frame(out: &mut impl Write, bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(LinkError::TooBig);
    }
    let mut frame = Vec::with_capacity(bytes.len() + 2);
    frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    frame.extend_from_slice(bytes);
    out.write_all(&frame)?;
    Ok(())
}

pub fn read_frame(input: &mut impl Read) -> Result<Vec<u8>> {
    let mut len = [0u8; 2];
    input.read_exact(&mut len)?;
    let len = u16::from_be_bytes(len) as usize;
    let mut bytes = vec![0u8; len];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn split(state: StatelessTransportState) -> (Sender, Receiver) {
    let state = Arc::new(Mutex::new(state));
    (Sender { state: Arc::clone(&state), nonce: 0 }, Receiver { state, nonce: 0, plain: Vec::new() })
}

/// The writing half.
pub struct Sender {
    state: Arc<Mutex<StatelessTransportState>>,
    nonce: u64,
}

impl Sender {
    /// Sends one application message (whole, or not at all as far as the caller knows: a failed
    /// write leaves the connection to be dropped).
    pub fn send(&mut self, out: &mut impl Write, message: &[u8]) -> Result<()> {
        if message.len() > MAX_MESSAGE {
            return Err(LinkError::TooBig);
        }
        let mut plain = Vec::with_capacity(message.len() + 4);
        plain.extend_from_slice(&(message.len() as u32).to_be_bytes());
        plain.extend_from_slice(message);
        let mut sealed = vec![0u8; MAX_FRAME];
        let mut wire = Vec::with_capacity(plain.len() + plain.len() / MAX_PLAIN * 18 + 18);
        for chunk in plain.chunks(MAX_PLAIN) {
            let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.nonce > 0 && self.nonce.is_multiple_of(REKEY_EVERY) {
                state.rekey_outgoing();
            }
            let len = state.write_message(self.nonce, chunk, &mut sealed)?;
            drop(state);
            self.nonce += 1;
            wire.extend_from_slice(&(len as u16).to_be_bytes());
            wire.extend_from_slice(&sealed[..len]);
        }
        out.write_all(&wire)?;
        out.flush()?;
        Ok(())
    }
}

/// The reading half.
pub struct Receiver {
    state: Arc<Mutex<StatelessTransportState>>,
    nonce: u64,
    plain: Vec<u8>,
}

impl Receiver {
    /// The next whole application message. A frame that doesn't open ends the connection.
    pub fn recv(&mut self, input: &mut impl Read) -> Result<Vec<u8>> {
        loop {
            if self.plain.len() >= 4 {
                let len = u32::from_be_bytes([self.plain[0], self.plain[1], self.plain[2], self.plain[3]]) as usize;
                if len > MAX_MESSAGE {
                    return Err(LinkError::TooBig);
                }
                if self.plain.len() >= 4 + len {
                    let message = self.plain[4..4 + len].to_vec();
                    self.plain.drain(..4 + len);
                    return Ok(message);
                }
            }
            let frame = read_frame(input)?;
            let mut opened = vec![0u8; frame.len()];
            let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.nonce > 0 && self.nonce.is_multiple_of(REKEY_EVERY) {
                state.rekey_incoming();
            }
            let len = state.read_message(self.nonce, &frame, &mut opened)?;
            drop(state);
            self.nonce += 1;
            self.plain.extend_from_slice(&opened[..len]);
            if self.plain.len() > MAX_MESSAGE + 4 {
                return Err(LinkError::TooBig);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::noise::{keypair, Hand};
    use std::io::Cursor;

    #[test]
    fn rekey_keeps_both_halves_in_step() {
        let mac = keypair().unwrap();
        let phone = keypair().unwrap();
        let mut a = Hand::initiator(None, &phone, &mac.public).unwrap();
        let mut b = Hand::responder(None, &mac).unwrap();
        let mut w = Vec::new();
        a.write(&mut w, b"").unwrap();
        b.read(&mut Cursor::new(&w)).unwrap();
        let mut w2 = Vec::new();
        b.write(&mut w2, b"").unwrap();
        a.read(&mut Cursor::new(&w2)).unwrap();
        let (mut tx, _, _) = a.finish().unwrap();
        let (_, mut rx, _) = b.finish().unwrap();
        let mut stream = Vec::new();
        for i in 0..(super::REKEY_EVERY + 5) {
            tx.send(&mut stream, format!("{i}").as_bytes()).unwrap();
        }
        let mut input = Cursor::new(stream);
        for i in 0..(super::REKEY_EVERY + 5) {
            assert_eq!(rx.recv(&mut input).unwrap(), format!("{i}").as_bytes());
        }
    }

    #[test]
    fn a_tampered_frame_is_refused() {
        let mac = keypair().unwrap();
        let phone = keypair().unwrap();
        let mut a = Hand::initiator(None, &phone, &mac.public).unwrap();
        let mut b = Hand::responder(None, &mac).unwrap();
        let mut w = Vec::new();
        a.write(&mut w, b"").unwrap();
        b.read(&mut Cursor::new(&w)).unwrap();
        let mut w2 = Vec::new();
        b.write(&mut w2, b"").unwrap();
        a.read(&mut Cursor::new(&w2)).unwrap();
        let (mut tx, _, _) = a.finish().unwrap();
        let (_, mut rx, _) = b.finish().unwrap();
        let mut stream = Vec::new();
        tx.send(&mut stream, b"hello").unwrap();
        let last = stream.len() - 1;
        stream[last] ^= 1;
        assert!(rx.recv(&mut Cursor::new(stream)).is_err());
    }
}
