//! MQTT 3.1.1 packet encoding and incremental decoding.
use super::*;

fn encode_remaining_len(mut len: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if len == 0 {
            break;
        }
    }
}

fn push_mqtt_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

fn push_mqtt_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

pub(super) fn build_connect_packet(cfg: &MqttConfig, client_id: &str) -> Vec<u8> {
    let mut vh_payload = Vec::with_capacity(128);
    // Protocol Name "MQTT", Level 4 (3.1.1)
    push_mqtt_str(&mut vh_payload, "MQTT");
    vh_payload.push(4);

    let mut flags: u8 = 0;
    if cfg.clean_session {
        flags |= 0x02;
    }
    if cfg.will_topic.is_some() {
        flags |= 0x04;
        flags |= (cfg.will_qos.min(2)) << 3;
        if cfg.will_retain {
            flags |= 0x20;
        }
    }
    if cfg.username.is_some() {
        flags |= 0x80;
        if cfg.password.is_some() {
            flags |= 0x40;
        }
    }
    vh_payload.push(flags);
    vh_payload.extend_from_slice(&cfg.keep_alive_sec.to_be_bytes());

    push_mqtt_str(&mut vh_payload, client_id);
    if let Some(ref wt) = cfg.will_topic {
        push_mqtt_str(&mut vh_payload, wt);
        push_mqtt_bytes(
            &mut vh_payload,
            cfg.will_payload.as_deref().unwrap_or("").as_bytes(),
        );
    }
    if let Some(ref u) = cfg.username {
        push_mqtt_str(&mut vh_payload, u);
        if let Some(ref p) = cfg.password {
            push_mqtt_bytes(&mut vh_payload, p.as_bytes());
        }
    }

    let mut pkt = Vec::with_capacity(5 + vh_payload.len());
    pkt.push(0x10); // CONNECT
    encode_remaining_len(vh_payload.len(), &mut pkt);
    pkt.extend_from_slice(&vh_payload);
    pkt
}

pub(super) fn build_subscribe_packet(pid: u16, topics: &[String]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&pid.to_be_bytes());
    for t in topics {
        push_mqtt_str(&mut body, t);
        body.push(0); // QoS 0
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0x82); // SUBSCRIBE
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

pub(super) fn build_unsubscribe_packet(pid: u16, topics: &[String]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&pid.to_be_bytes());
    for t in topics {
        push_mqtt_str(&mut body, t);
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0xA2); // UNSUBSCRIBE
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

pub(super) fn build_publish_packet(
    topic: &str,
    payload: &[u8],
    qos: u8,
    retain: bool,
    pid: Option<u16>,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(topic.len() + payload.len() + 4);
    push_mqtt_str(&mut body, topic);
    if qos > 0
        && let Some(id) = pid
    {
        body.extend_from_slice(&id.to_be_bytes());
    }
    body.extend_from_slice(payload);

    let mut hdr = 0x30 | ((qos.min(2)) << 1);
    if retain {
        hdr |= 0x01;
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(hdr);
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

pub(super) fn build_ack_packet(pkt_type_hdr: u8, pid: u16) -> [u8; 4] {
    let b = pid.to_be_bytes();
    [pkt_type_hdr, 2, b[0], b[1]]
}

#[derive(Debug)]
pub(super) struct RawPacket {
    pub(super) header: u8,
    pub(super) body: Vec<u8>,
}

pub(super) fn try_parse_mqtt_packet(buf: &mut Vec<u8>) -> Result<Option<RawPacket>, &'static str> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let header = buf[0];
    let mut mult: usize = 1;
    let mut rem_len: usize = 0;
    let mut idx: usize = 1;
    loop {
        if idx >= buf.len() {
            return Ok(None);
        }
        let b = buf[idx];
        idx += 1;
        rem_len += ((b & 0x7f) as usize) * mult;
        if rem_len > MAX_MQTT_PACKET {
            return Err("protocol");
        }
        if (b & 0x80) == 0 {
            break;
        }
        if idx >= 5 {
            return Err("protocol");
        }
        mult *= 128;
    }
    if buf.len() < idx + rem_len {
        return Ok(None);
    }
    let body = buf[idx..idx + rem_len].to_vec();
    buf.drain(..idx + rem_len);
    Ok(Some(RawPacket { header, body }))
}

/// Cancel-safe MQTT packet reader backed by a persistent caller buffer.
pub(super) async fn read_mqtt_packet_buf(
    t: &mut Transport,
    rx_buf: &mut Vec<u8>,
) -> Result<RawPacket, &'static str> {
    loop {
        if let Some(pkt) = try_parse_mqtt_packet(rx_buf)? {
            return Ok(pkt);
        }
        let n = t.read_chunk(rx_buf).await.map_err(|_| "other")?;
        if n == 0 {
            return Err("other");
        }
    }
}

pub(super) async fn read_mqtt_packet(t: &mut Transport) -> Result<RawPacket, &'static str> {
    let mut buf = Vec::new();
    read_mqtt_packet_buf(t, &mut buf).await
}

pub(super) fn parse_publish_packet(pkt: &RawPacket) -> Option<(String, Vec<u8>, u8, Option<u16>)> {
    let qos = (pkt.header >> 1) & 0x03;
    if pkt.body.len() < 2 {
        return None;
    }
    let tlen = u16::from_be_bytes([pkt.body[0], pkt.body[1]]) as usize;
    if 2 + tlen > pkt.body.len() {
        return None;
    }
    let topic = std::str::from_utf8(&pkt.body[2..2 + tlen])
        .ok()?
        .to_string();
    let mut off = 2 + tlen;
    let pid = if qos > 0 {
        if off + 2 > pkt.body.len() {
            return None;
        }
        let id = u16::from_be_bytes([pkt.body[off], pkt.body[off + 1]]);
        off += 2;
        Some(id)
    } else {
        None
    };
    Some((topic, pkt.body[off..].to_vec(), qos, pid))
}
