//! Minimal MQTT 3.1.1 codec covering what a read-only viewer needs.

#[derive(Debug, PartialEq)]
pub enum Packet {
    ConnAck {
        code: u8,
    },
    Publish {
        topic: String,
        payload: Vec<u8>,
        qos: u8,
        pkid: Option<u16>,
    },
    SubAck {
        ok: bool,
    },
    UnsubAck,
    PingResp,
    Other(u8),
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn frame(header: u8, body: Vec<u8>) -> Vec<u8> {
    let mut out = vec![header];
    let mut n = body.len();
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
    out.extend(body);
    out
}

pub fn connect(
    client_id: &str,
    username: Option<&str>,
    password: Option<&str>,
    keep_alive: u16,
) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, "MQTT");
    b.push(4);
    let mut flags = 0x02;
    if username.is_some() {
        flags |= 0x80;
        // MQTT 3.1.1 only allows a password together with a username.
        if password.is_some() {
            flags |= 0x40;
        }
    }
    b.push(flags);
    b.extend_from_slice(&keep_alive.to_be_bytes());
    put_str(&mut b, client_id);
    if let Some(u) = username {
        put_str(&mut b, u);
        if let Some(p) = password {
            put_str(&mut b, p);
        }
    }
    frame(0x10, b)
}

pub fn subscribe(pkid: u16, topic: &str) -> Vec<u8> {
    let mut b = pkid.to_be_bytes().to_vec();
    put_str(&mut b, topic);
    b.push(0);
    frame(0x82, b)
}

pub fn unsubscribe(pkid: u16, topic: &str) -> Vec<u8> {
    let mut b = pkid.to_be_bytes().to_vec();
    put_str(&mut b, topic);
    frame(0xA2, b)
}

pub fn puback(pkid: u16) -> Vec<u8> {
    frame(0x40, pkid.to_be_bytes().to_vec())
}

pub fn pingreq() -> Vec<u8> {
    vec![0xC0, 0]
}

pub fn connack_error(code: u8) -> &'static str {
    match code {
        1 => "Protokollversion nicht unterstützt",
        2 => "Client-ID abgelehnt",
        3 => "Server nicht verfügbar",
        4 => "Benutzername oder Passwort falsch",
        5 => "Nicht autorisiert",
        _ => "Verbindung abgelehnt",
    }
}

/// Reassembles packets from a byte stream that may split or batch them arbitrarily.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Packet>, String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        while let Some((packet, used)) = parse(&self.buf)? {
            out.push(packet);
            self.buf.drain(..used);
        }
        Ok(out)
    }
}

fn read_u16(b: &[u8], pos: usize) -> Result<u16, String> {
    match b.get(pos..pos + 2) {
        Some(s) => Ok(u16::from_be_bytes([s[0], s[1]])),
        None => Err("MQTT-Paket zu kurz".into()),
    }
}

fn parse(buf: &[u8]) -> Result<Option<(Packet, usize)>, String> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let mut len = 0usize;
    let mut mult = 1usize;
    let mut i = 1;
    loop {
        if i > 4 {
            return Err("Ungültige MQTT-Paketlänge".into());
        }
        let Some(&b) = buf.get(i) else {
            return Ok(None);
        };
        len += (b & 0x7f) as usize * mult;
        mult *= 128;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
    }
    let total = i + len;
    if buf.len() < total {
        return Ok(None);
    }
    let header = buf[0];
    let body = &buf[i..total];
    let packet = match header >> 4 {
        2 => Packet::ConnAck {
            code: *body.get(1).ok_or("CONNACK zu kurz")?,
        },
        3 => {
            let qos = (header >> 1) & 3;
            let tl = read_u16(body, 0)? as usize;
            let topic_bytes = body.get(2..2 + tl).ok_or("PUBLISH zu kurz")?;
            let topic = String::from_utf8_lossy(topic_bytes).into_owned();
            let mut pos = 2 + tl;
            let pkid = if qos > 0 {
                let id = read_u16(body, pos)?;
                pos += 2;
                Some(id)
            } else {
                None
            };
            Packet::Publish {
                topic,
                payload: body[pos..].to_vec(),
                qos,
                pkid,
            }
        }
        9 => Packet::SubAck {
            ok: body.get(2).is_some_and(|&c| c < 0x80),
        },
        11 => Packet::UnsubAck,
        13 => Packet::PingResp,
        t => Packet::Other(t),
    };
    Ok(Some((packet, total)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_with_credentials() {
        let p = connect("id", Some("u"), Some("pw"), 30);
        assert_eq!(
            p,
            vec![
                0x10, 21, 0, 4, b'M', b'Q', b'T', b'T', 4, 0xC2, 0, 30, 0, 2, b'i', b'd', 0, 1,
                b'u', 0, 2, b'p', b'w'
            ]
        );
    }

    #[test]
    fn connect_without_credentials() {
        let p = connect("id", None, Some("pw"), 30);
        assert_eq!(p[9], 0x02);
        assert_eq!(p.len(), 2 + 10 + 4);
    }

    #[test]
    fn subscribe_packet() {
        assert_eq!(
            subscribe(1, "a/#"),
            vec![0x82, 8, 0, 1, 0, 3, b'a', b'/', b'#', 0]
        );
        assert_eq!(unsubscribe(2, "a"), vec![0xA2, 5, 0, 2, 0, 1, b'a']);
    }

    #[test]
    fn long_remaining_length() {
        let topic = "t".repeat(200);
        let p = subscribe(1, &topic);
        assert_eq!(&p[1..3], &[0xCD, 0x01]); // 205
    }

    #[test]
    fn decode_split_and_batched() {
        let mut d = Decoder::default();
        let mut stream = vec![0x20, 2, 0, 0];
        stream.extend([0x30, 7, 0, 3, b'a', b'/', b'b', b'h', b'i']);
        stream.extend([0x32, 7, 0, 1, b'x', 0, 9, b'4', b'2']);
        stream.extend([0xD0, 0]);
        let (a, b) = stream.split_at(6);
        assert_eq!(d.push(a).unwrap(), vec![Packet::ConnAck { code: 0 }]);
        let rest = d.push(b).unwrap();
        assert_eq!(
            rest,
            vec![
                Packet::Publish {
                    topic: "a/b".into(),
                    payload: b"hi".to_vec(),
                    qos: 0,
                    pkid: None
                },
                Packet::Publish {
                    topic: "x".into(),
                    payload: b"42".to_vec(),
                    qos: 1,
                    pkid: Some(9)
                },
                Packet::PingResp,
            ]
        );
    }

    #[test]
    fn decode_large_publish() {
        let payload = vec![b'z'; 300];
        let mut body = vec![0, 1, b't'];
        body.extend(&payload);
        let pkt = frame(0x30, body);
        let mut d = Decoder::default();
        let mut got = Vec::new();
        for chunk in pkt.chunks(7) {
            got.extend(d.push(chunk).unwrap());
        }
        assert_eq!(
            got,
            vec![Packet::Publish {
                topic: "t".into(),
                payload,
                qos: 0,
                pkid: None
            }]
        );
    }

    #[test]
    fn suback_failure() {
        let mut d = Decoder::default();
        assert_eq!(
            d.push(&[0x90, 3, 0, 1, 0x80]).unwrap(),
            vec![Packet::SubAck { ok: false }]
        );
    }
}
