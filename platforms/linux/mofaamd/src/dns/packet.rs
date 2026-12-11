//! The small part of the DNS wire format (RFC 1035) the filter needs: read
//! the question, and build a blocked or NXDOMAIN answer. Everything else is
//! forwarded byte for byte.

const HEADER: usize = 12;
pub const TYPE_A: u16 = 1;
pub const TYPE_AAAA: u16 = 28;
const RCODE_NOERROR: u8 = 0;
const RCODE_FORMERR: u8 = 1;
const RCODE_SERVFAIL: u8 = 2;
const RCODE_NXDOMAIN: u8 = 3;
/// Short, so a blocked site works again soon after the session ends.
const BLOCK_TTL: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    /// Lowercase name without the trailing dot, e.g. `www.example.org`.
    pub name: String,
    pub qtype: u16,
    /// Byte offset just after the question section.
    end: usize,
}

/// Reads the single question of a standard query. Returns `None` for
/// anything else (responses, several questions, compressed names, junk).
pub fn parse_query(msg: &[u8]) -> Option<Question> {
    if msg.len() < HEADER {
        return None;
    }
    let is_response = msg[2] & 0x80 != 0;
    let opcode = (msg[2] >> 3) & 0x0f;
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]);
    if is_response || opcode != 0 || qdcount != 1 {
        return None;
    }
    let mut pos = HEADER;
    let mut labels: Vec<String> = Vec::new();
    loop {
        let len = *msg.get(pos)? as usize;
        pos += 1;
        if len == 0 {
            break;
        }
        // 0xC0 = compression pointer, not allowed in a query's question.
        if len > 63 {
            return None;
        }
        let label = msg.get(pos..pos + len)?;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        pos += len;
        if pos - HEADER > 255 {
            return None;
        }
    }
    let qtype = u16::from_be_bytes([*msg.get(pos)?, *msg.get(pos + 1)?]);
    msg.get(pos + 2..pos + 4)?; // qclass
    Some(Question {
        name: labels.join("."),
        qtype,
        end: pos + 4,
    })
}

/// Answer for a blocked name: `0.0.0.0` for A, `::` for AAAA (connections
/// fail at once instead of timing out), NXDOMAIN for other types.
pub fn blocked_answer(query: &[u8], q: &Question) -> Vec<u8> {
    let rdata: &[u8] = match q.qtype {
        TYPE_A => &[0; 4],
        TYPE_AAAA => &[0; 16],
        _ => return reply(query, q, RCODE_NXDOMAIN),
    };
    let mut out = reply(query, q, RCODE_NOERROR);
    out[7] = 1; // ancount
    out.extend_from_slice(&[0xC0, 0x0C]); // name: pointer to the question
    out.extend_from_slice(&q.qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // class IN
    out.extend_from_slice(&BLOCK_TTL.to_be_bytes());
    out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(rdata);
    out
}

pub fn nxdomain(query: &[u8], q: &Question) -> Vec<u8> {
    reply(query, q, RCODE_NXDOMAIN)
}

pub fn servfail(query: &[u8], q: &Question) -> Vec<u8> {
    reply(query, q, RCODE_SERVFAIL)
}

/// FORMERR for a message that can't be parsed but has a header.
pub fn formerr(query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < HEADER || query[2] & 0x80 != 0 {
        return None;
    }
    let mut out = query[..HEADER].to_vec();
    out[2] = 0x80 | (query[2] & 0x79); // QR, keep opcode and RD
    out[3] = 0x80 | RCODE_FORMERR;
    out[4..HEADER].fill(0);
    Some(out)
}

/// Header + the original question, with no answer records.
fn reply(query: &[u8], q: &Question, rcode: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(q.end + 32);
    out.extend_from_slice(&query[..2]); // id
    out.push(0x80 | (query[2] & 0x79)); // QR, opcode, RD; AA and TC cleared
    out.push(0x80 | rcode); // RA
    out.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // qd=1 an=0 ns=0 ar=0
    out.extend_from_slice(&query[HEADER..q.end]);
    out
}

/// The id of a DNS message, used to match an upstream answer to its query.
pub fn id(msg: &[u8]) -> Option<[u8; 2]> {
    Some([*msg.first()?, *msg.get(1)?])
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Builds a standard query with EDNS-free header and RD set.
    pub fn query(name: &str, qtype: u16) -> Vec<u8> {
        let mut m = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.').filter(|l| !l.is_empty()) {
            m.push(label.len() as u8);
            m.extend_from_slice(label.as_bytes());
        }
        m.push(0);
        m.extend_from_slice(&qtype.to_be_bytes());
        m.extend_from_slice(&1u16.to_be_bytes());
        m
    }

    fn rcode(m: &[u8]) -> u8 {
        m[3] & 0x0f
    }

    #[test]
    fn parses_question() {
        let q = parse_query(&query("WWW.Example.org", TYPE_A)).unwrap();
        assert_eq!(q.name, "www.example.org");
        assert_eq!(q.qtype, TYPE_A);
    }

    #[test]
    fn rejects_bad_messages() {
        assert!(parse_query(&[]).is_none());
        assert!(parse_query(&[0; 11]).is_none());
        let mut resp = query("a.com", TYPE_A);
        resp[2] |= 0x80;
        assert!(parse_query(&resp).is_none());
        let full = query("example.org", TYPE_A);
        for cut in 12..full.len() {
            assert!(parse_query(&full[..cut]).is_none(), "cut at {cut}");
        }
        let mut ptr = full[..12].to_vec();
        ptr.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1]);
        assert!(parse_query(&ptr).is_none());
    }

    #[test]
    fn never_panics_on_random_input() {
        let mut x: u32 = 1;
        for _ in 0..20_000 {
            let len = (x % 80) as usize;
            let msg: Vec<u8> = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            if let Some(q) = parse_query(&msg) {
                let _ = blocked_answer(&msg, &q);
            }
            let _ = formerr(&msg);
        }
    }

    #[test]
    fn blocked_a_is_zero_address() {
        let qm = query("example.org", TYPE_A);
        let q = parse_query(&qm).unwrap();
        let a = blocked_answer(&qm, &q);
        assert_eq!(&a[..2], &[0x12, 0x34]);
        assert_eq!(a[2] & 0x80, 0x80);
        assert_eq!(rcode(&a), 0);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 1);
        assert!(a.ends_with(&[0, 4, 0, 0, 0, 0]));
    }

    #[test]
    fn blocked_aaaa_and_other_types() {
        let qm = query("example.org", TYPE_AAAA);
        let a = blocked_answer(&qm, &parse_query(&qm).unwrap());
        assert!(a.ends_with(&[0u8; 16]));
        let qm = query("example.org", 16);
        let a = blocked_answer(&qm, &parse_query(&qm).unwrap());
        assert_eq!(rcode(&a), 3);
    }

    #[test]
    fn nxdomain_and_formerr() {
        let qm = query("use-application-dns.net", TYPE_A);
        let a = nxdomain(&qm, &parse_query(&qm).unwrap());
        assert_eq!(rcode(&a), 3);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 0);
        let f = formerr(&qm[..12]).unwrap();
        assert_eq!(rcode(&f), 1);
    }
}
