//! The two handshakes. Pairing is `Noise_IKpsk2`: the phone knows the Mac's static key from the
//! QR and both know the QR's one-time secret, which is mixed in at the end of the Mac's answer, so
//! a phone without it can't read that answer and the Mac learns the phone had it from the phone's
//! first transport message. Every later connection is `Noise_IK`: the Mac reads the phone's static
//! key out of the first message and answers only a key it paired. The news line is `Noise_IK` as
//! well, under a prologue of its own and with the phone's news key, which the Mac answers only for
//! `notice.recent` (`MODE_NEWS`).

use crate::{wire, LinkError, Result, NEWS_PROLOGUE, PROLOGUE};
use snow::{Builder, HandshakeState};
use std::io::{Read, Write};

pub const PAIR: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
pub const DAILY: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// The byte a connection starts with, before any Noise message: which handshake follows.
pub const MODE_PAIR: u8 = b'P';
pub const MODE_DAILY: u8 = b'D';
/// The news line: what the lock screen may name of a wake, and nothing else.
pub const MODE_NEWS: u8 = b'N';

/// An X25519 key pair.
#[derive(Clone)]
pub struct Keypair {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

impl std::fmt::Debug for Keypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The private half is never printed, a debug line neither.
        write!(f, "Keypair({})", crate::hex(&self.public[..6]))
    }
}

/// A new static key pair.
pub fn keypair() -> Result<Keypair> {
    let pair = Builder::new(DAILY.parse()?).generate_keypair()?;
    Ok(Keypair { private: to32(&pair.private)?, public: to32(&pair.public)? })
}

fn to32(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes.try_into().map_err(|_| LinkError::Bad("key length"))
}

/// One handshake under way, on either side.
pub struct Hand {
    state: HandshakeState,
}

impl Hand {
    /// The phone's side: `psk` for pairing, none for a daily connection.
    pub fn initiator(psk: Option<&[u8; 32]>, local: &Keypair, mac: &[u8; 32]) -> Result<Hand> {
        let params = if psk.is_some() { PAIR } else { DAILY };
        let mut builder = Builder::new(params.parse()?).prologue(PROLOGUE)?.local_private_key(&local.private)?.remote_public_key(mac)?;
        if let Some(psk) = psk {
            builder = builder.psk(2, psk)?;
        }
        Ok(Hand { state: builder.build_initiator()? })
    }

    /// The Mac's side: `psk`, the pending pairing's secret, for pairing; none for a daily one.
    pub fn responder(psk: Option<&[u8; 32]>, local: &Keypair) -> Result<Hand> {
        let params = if psk.is_some() { PAIR } else { DAILY };
        let mut builder = Builder::new(params.parse()?).prologue(PROLOGUE)?.local_private_key(&local.private)?;
        if let Some(psk) = psk {
            builder = builder.psk(2, psk)?;
        }
        Ok(Hand { state: builder.build_responder()? })
    }

    /// The phone's side of the news line, with its news key.
    pub fn news_initiator(local: &Keypair, mac: &[u8; 32]) -> Result<Hand> {
        let builder = Builder::new(DAILY.parse()?).prologue(NEWS_PROLOGUE)?.local_private_key(&local.private)?.remote_public_key(mac)?;
        Ok(Hand { state: builder.build_initiator()? })
    }

    /// The Mac's side of the news line.
    pub fn news_responder(local: &Keypair) -> Result<Hand> {
        let builder = Builder::new(DAILY.parse()?).prologue(NEWS_PROLOGUE)?.local_private_key(&local.private)?;
        Ok(Hand { state: builder.build_responder()? })
    }

    /// Writes this side's next handshake message, carrying `payload`.
    pub fn write(&mut self, out: &mut impl Write, payload: &[u8]) -> Result<()> {
        let mut message = vec![0u8; wire::MAX_FRAME];
        let len = self.state.write_message(payload, &mut message)?;
        wire::write_frame(out, &message[..len])?;
        Ok(())
    }

    /// Reads the other side's next handshake message and gives its payload.
    pub fn read(&mut self, input: &mut impl Read) -> Result<Vec<u8>> {
        let frame = wire::read_frame(input)?;
        let mut payload = vec![0u8; wire::MAX_FRAME];
        let len = self.state.read_message(&frame, &mut payload)?;
        payload.truncate(len);
        Ok(payload)
    }

    /// The other side's static key, once its message that carries it was read.
    pub fn remote(&self) -> Option<[u8; 32]> {
        self.state.get_remote_static().and_then(|key| key.try_into().ok())
    }

    /// The handshake's hash so far (the whole of it once finished): what the SAS and every act's
    /// signature are bound to.
    pub fn hash(&self) -> [u8; 32] {
        let mut hash = [0u8; 32];
        let got = self.state.get_handshake_hash();
        hash[..got.len().min(32)].copy_from_slice(&got[..got.len().min(32)]);
        hash
    }

    /// The finished handshake as the two halves of the encrypted stream.
    pub fn finish(self) -> Result<(wire::Sender, wire::Receiver, [u8; 32])> {
        if !self.state.is_handshake_finished() {
            return Err(LinkError::Bad("handshake not finished"));
        }
        let hash = self.hash();
        let (sender, receiver) = wire::split(self.state.into_stateless_transport_mode()?);
        Ok((sender, receiver, hash))
    }
}

/// The six digits both screens show while pairing: the handshake hash's first four bytes as a
/// big-endian number, below a million.
pub fn sas(hash: &[u8; 32]) -> String {
    let number = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    format!("{:06}", number % 1_000_000)
}

/// Reads the mode byte a connection starts with.
pub fn read_mode(input: &mut impl Read) -> Result<u8> {
    let mut mode = [0u8; 1];
    input.read_exact(&mut mode)?;
    match mode[0] {
        MODE_PAIR | MODE_DAILY | MODE_NEWS => Ok(mode[0]),
        _ => Err(LinkError::Bad("mode")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn pipe() -> (Vec<u8>, usize) {
        (Vec::new(), 0)
    }

    #[test]
    fn pairing_and_daily_agree_on_hash_and_stream() {
        let mac = keypair().unwrap();
        let phone = keypair().unwrap();
        let psk = crate::random32();

        // Pairing.
        let mut a = Hand::initiator(Some(&psk), &phone, &mac.public).unwrap();
        let mut b = Hand::responder(Some(&psk), &mac).unwrap();
        let (mut wire1, _) = pipe();
        a.write(&mut wire1, b"{\"kind\":\"pair\"}").unwrap();
        let payload = b.read(&mut Cursor::new(&wire1)).unwrap();
        assert_eq!(payload, b"{\"kind\":\"pair\"}");
        assert_eq!(b.remote().unwrap(), phone.public);
        let mut wire2 = Vec::new();
        b.write(&mut wire2, b"{\"mac\":\"M\"}").unwrap();
        assert_eq!(a.read(&mut Cursor::new(&wire2)).unwrap(), b"{\"mac\":\"M\"}");
        assert_eq!(a.hash(), b.hash());
        assert_eq!(sas(&a.hash()), sas(&b.hash()));
        let (mut a_tx, _a_rx, _) = a.finish().unwrap();
        let (_b_tx, mut b_rx, _) = b.finish().unwrap();
        let mut stream = Vec::new();
        a_tx.send(&mut stream, b"{\"t\":\"pair-ready\"}").unwrap();
        let big = vec![b'x'; 200_000];
        a_tx.send(&mut stream, &big).unwrap();
        let mut input = Cursor::new(stream);
        assert_eq!(b_rx.recv(&mut input).unwrap(), b"{\"t\":\"pair-ready\"}");
        assert_eq!(b_rx.recv(&mut input).unwrap(), big);
    }

    #[test]
    fn a_wrong_psk_fails_the_phone_reading_the_answer() {
        let mac = keypair().unwrap();
        let phone = keypair().unwrap();
        let mut a = Hand::initiator(Some(&[1u8; 32]), &phone, &mac.public).unwrap();
        let mut b = Hand::responder(Some(&[2u8; 32]), &mac).unwrap();
        let mut wire1 = Vec::new();
        a.write(&mut wire1, b"x").unwrap();
        // The first message carries no psk: the Mac reads it all the same.
        b.read(&mut Cursor::new(&wire1)).unwrap();
        let mut wire2 = Vec::new();
        b.write(&mut wire2, b"y").unwrap();
        assert!(a.read(&mut Cursor::new(&wire2)).is_err());
    }

    #[test]
    fn daily_to_a_wrong_mac_key_fails() {
        let mac = keypair().unwrap();
        let other = keypair().unwrap();
        let phone = keypair().unwrap();
        let mut a = Hand::initiator(None, &phone, &other.public).unwrap();
        let mut b = Hand::responder(None, &mac).unwrap();
        let mut wire1 = Vec::new();
        a.write(&mut wire1, b"x").unwrap();
        assert!(b.read(&mut Cursor::new(&wire1)).is_err());
    }

    #[test]
    fn news_and_daily_never_pass_for_each_other() {
        let mac = keypair().unwrap();
        let phone = keypair().unwrap();
        // A news handshake read as a daily one fails, and the other way round.
        let mut a = Hand::news_initiator(&phone, &mac.public).unwrap();
        let mut b = Hand::responder(None, &mac).unwrap();
        let mut wire1 = Vec::new();
        a.write(&mut wire1, b"x").unwrap();
        assert!(b.read(&mut Cursor::new(&wire1)).is_err());
        let mut a = Hand::initiator(None, &phone, &mac.public).unwrap();
        let mut b = Hand::news_responder(&mac).unwrap();
        let mut wire1 = Vec::new();
        a.write(&mut wire1, b"x").unwrap();
        assert!(b.read(&mut Cursor::new(&wire1)).is_err());
        // Two news ends agree.
        let mut a = Hand::news_initiator(&phone, &mac.public).unwrap();
        let mut b = Hand::news_responder(&mac).unwrap();
        let mut wire1 = Vec::new();
        a.write(&mut wire1, b"{}").unwrap();
        assert_eq!(b.read(&mut Cursor::new(&wire1)).unwrap(), b"{}");
        assert_eq!(b.remote().unwrap(), phone.public);
        let mut wire2 = Vec::new();
        b.write(&mut wire2, b"{}").unwrap();
        a.read(&mut Cursor::new(&wire2)).unwrap();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(read_mode(&mut Cursor::new(vec![MODE_NEWS])).unwrap(), MODE_NEWS);
    }

    #[test]
    fn sas_is_six_digits() {
        assert_eq!(sas(&[0u8; 32]), "000000");
        let mut hash = [0u8; 32];
        hash[..4].copy_from_slice(&0xffff_ffffu32.to_be_bytes());
        assert_eq!(sas(&hash), format!("{:06}", 0xffff_ffffu32 % 1_000_000));
    }
}
